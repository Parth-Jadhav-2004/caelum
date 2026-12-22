//! Linux installation formats share one file list. Use a relative link for
//! each launcher so the same layout also works inside an AppImage mount.
use super::*;
use flate2::{Compression, write::GzEncoder};
use tar::{Builder, EntryType, Header};

const URL: &str = "https://github.com/Parth-Jadhav-2004/caelum";
const SUMMARY: &str = "Local or online dictation with optional local history";
const DESKTOP: &str = "io.caelum.Dictation.desktop";
const EXECUTABLE: &str = "opt/caelum/bin/caelum";
const COMMANDS: [&str; 3] = ["caelum", "caelum-desktop", "caelum-engine"];

pub fn distribution(args: &[String]) -> Result<Option<&str>> {
    let mut targets = args
        .iter()
        .filter_map(|a| a.strip_prefix("--distribution="));
    let Some(target) = targets.next() else {
        return Ok(None);
    };
    ensure!(
        cfg!(target_os = "linux")
            && targets.next().is_none()
            && matches!(
                target,
                "debian-12" | "ubuntu-24.04" | "ubuntu-26.04" | "arch" | "fedora-43" | "appimage"
            ),
        "Choose one supported distribution on a matching Linux build host."
    );
    if let Ok(channel) = env::var("CAELUM_RELEASE_TARGET") {
        ensure!(
            channel == target,
            "The update target must match the selected package."
        );
    }
    Ok(Some(target))
}

fn destination(path: &Path) -> Result<PathBuf> {
    Ok(if let Ok(name) = path.strip_prefix("lib/caelum") {
        Path::new("opt/caelum/bin").join(name)
    } else if let Ok(name) = path.strip_prefix("legacy-update") {
        Path::new("opt/caelum/lib/caelum").join(name)
    } else if path.starts_with("share") {
        Path::new("usr").join(path)
    } else {
        let name = path
            .strip_prefix("licenses")
            .context("Unexpected Linux file.")?;
        Path::new("usr/share/licenses/caelum").join(name)
    })
}

fn header(epoch: u64, mode: u32, size: u64) -> Header {
    let mut h = Header::new_gnu();
    h.set_mode(mode);
    h.set_uid(0);
    h.set_gid(0);
    h.set_size(size);
    h.set_mtime(epoch);
    h
}

fn link<W: Write>(archive: &mut Builder<W>, name: &str, target: &str, epoch: u64) -> Result<()> {
    let mut h = header(epoch, 0o777, 0);
    h.set_entry_type(EntryType::Symlink);
    archive.append_link(&mut h, name, target)?;
    Ok(())
}

fn text<W: Write>(archive: &mut Builder<W>, name: &str, value: &str, epoch: u64) -> Result<()> {
    archive.append_data(
        &mut header(epoch, 0o644, value.len() as u64),
        name,
        value.as_bytes(),
    )?;
    Ok(())
}

fn payload<W: Write>(
    archive: &mut Builder<W>,
    stage: &Path,
    epoch: u64,
    target: &str,
) -> Result<()> {
    ensure!(
        stage.join("lib/caelum/caelum").is_file(),
        "Missing desktop executable."
    );
    let mut directories = std::collections::BTreeSet::new();
    let mut entries = Vec::new();
    for path in files(stage)? {
        let dest = destination(path.strip_prefix(stage)?)?;
        if let Some(parent) = dest.parent() {
            directories.insert(parent.to_owned());
        }
        entries.push((dest, path));
    }
    // Package managers need explicit parent entries to own and clean up
    // directories on removal. Never derive their mode from the builder's umask.
    directories.extend([
        PathBuf::from("usr/bin"),
        PathBuf::from("usr/share/doc/caelum"),
    ]);
    let parents = directories
        .iter()
        .flat_map(|p| p.ancestors())
        .collect::<std::collections::BTreeSet<_>>();
    for dir in parents {
        if !dir.as_os_str().is_empty() {
            let mut h = header(epoch, 0o755, 0);
            h.set_entry_type(EntryType::Directory);
            // Pacman includes the trailing slash in its directory lookup.
            // Missing it skips the directory's metadata during extraction.
            let mut path = dir.to_owned();
            if target == "arch" {
                path.push("");
            }
            archive.append_data(&mut h, path, io::empty())?;
        }
    }
    for (dest, path) in entries {
        let mode = if dest == Path::new(EXECUTABLE) {
            0o755
        } else {
            0o644
        };
        let file = File::open(&path)?;
        archive.append_data(&mut header(epoch, mode, file.metadata()?.len()), dest, file)?;
    }
    for name in COMMANDS {
        link(
            archive,
            &format!("usr/bin/{name}"),
            &format!("../../{EXECUTABLE}"),
            epoch,
        )?;
    }
    link(
        archive,
        "usr/share/doc/caelum/copyright",
        "../../licenses/caelum/LICENSE.txt",
        epoch,
    )?;
    Ok(())
}

fn control(target: &str, size: u64) -> String {
    let alsa = if target == "debian-12" {
        "libasound2"
    } else {
        "libasound2t64"
    };
    let kib = size.div_ceil(1024);
    format!("Package: caelum
Version: {VERSION}-1
Section: sound
Priority: optional
Architecture: amd64
Maintainer: Parth Jadhav <Parth-Jadhav-2004@users.noreply.github.com>
Depends: libc6 (>= 2.36), libgcc-s1, libstdc++6, libxcb1, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libvulkan1, libegl1, {alsa}, pulseaudio-utils, libnotify-bin, libsecret-tools, systemd, pkexec, xdg-utils, ca-certificates
Recommends: libgl1-mesa-dri, mesa-vulkan-drivers | vulkan-icd
Installed-Size: {kib}
Homepage: {URL}
Description: {SUMMARY}
 Use a downloaded speech model or an online transcription provider.
 You can disable local history. Exports remain separate.
")
}

// Debian's ar container has three ordered members. Stream the compressed
// data member from disk to keep packaging memory independent of model runtimes.
fn member(
    out: &mut impl Write,
    name: &str,
    epoch: u64,
    len: u64,
    mut data: impl io::Read,
) -> Result<()> {
    let name = format!("{name}/");
    ensure!(
        name.len() <= 16 && epoch < 1_000_000_000_000 && len < 10_000_000_000,
        "Member header overflow."
    );
    writeln!(
        out,
        "{name:<16}{epoch:<12}{:<6}{:<6}{:<8}{len:<10}`",
        0, 0, "100644"
    )?;
    ensure!(
        io::copy(&mut data, out)? == len,
        "Incomplete package member."
    );
    if !len.is_multiple_of(2) {
        out.write_all(b"\n")?;
    }
    Ok(())
}

fn deb(target: &str, stage: &Path, work: &Path, size: u64, epoch: u64) -> Result<String> {
    let mut metadata = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    text(&mut metadata, "control", &control(target, size), epoch)?;
    let control = metadata.into_inner()?.finish()?;
    let mut tmp = tempfile::tempfile_in(work)?;
    let mut tar = Builder::new(GzEncoder::new(&mut tmp, Compression::default()));
    payload(&mut tar, stage, epoch, target)?;
    tar.into_inner()?.finish()?;
    let name = format!("caelum_{VERSION}-1_{target}_amd64.deb");
    let mut out = File::create(work.join(&name))?;
    out.write_all(b"!<arch>\n")?;
    member(&mut out, "debian-binary", epoch, 4, &b"2.0\n"[..])?;
    member(
        &mut out,
        "control.tar.gz",
        epoch,
        control.len() as u64,
        &control[..],
    )?;
    io::Seek::rewind(&mut tmp)?;
    member(&mut out, "data.tar.gz", epoch, tmp.metadata()?.len(), tmp)?;
    Ok(name)
}

fn arch(stage: &Path, work: &Path, size: u64, epoch: u64) -> Result<String> {
    let mut info = format!(
        "pkgname = caelum
pkgbase = caelum
pkgver = {VERSION}-1
pkgdesc = {SUMMARY}
url = {URL}
builddate = {epoch}
packager = Caelum release build
size = {size}
arch = x86_64
license = MIT
"
    );
    for pkg in [
        "glibc",
        "gcc-libs",
        "alsa-lib",
        "libpulse",
        "libxcb",
        "libxkbcommon-x11",
        "wayland",
        "vulkan-icd-loader",
        "libglvnd",
        "libnotify",
        "libsecret",
        "systemd",
        "polkit",
        "xdg-utils",
        "ca-certificates",
    ] {
        info.push_str(&format!("depend = {pkg}\n"));
    }
    let source = work.join("package.tar");
    let mut tar = Builder::new(File::create(&source)?);
    text(&mut tar, ".PKGINFO", &info, epoch)?;
    payload(&mut tar, stage, epoch, "arch")?;
    drop(tar.into_inner()?);
    let name = format!("caelum-{VERSION}-1-x86_64.pkg.tar.zst");
    run(Command::new("zstd")
        .args(["-q", "-12"])
        .arg(source)
        .arg("-o")
        .arg(work.join(&name)))?;
    Ok(name)
}

fn rpm_spec() -> String {
    format!(
        r#"Name: caelum
Version: {VERSION}
Release: 1
Summary: {SUMMARY}
License: MIT
URL: {URL}
BuildArch: x86_64
AutoReqProv: no
Requires: glibc, libgcc, libstdc++, alsa-lib, libxcb, libxkbcommon-x11, libwayland-client, libwayland-egl, vulkan-loader, libglvnd-egl, pulseaudio-utils, libnotify, libsecret, systemd, polkit, xdg-utils, ca-certificates
%description
Use a downloaded speech model or an online transcription provider.
You can disable local history. Exports remain separate.
%install
mkdir -p "$RPM_BUILD_ROOT"
cp -a -- "$CAELUM_PAYLOAD/." "$RPM_BUILD_ROOT/"
%files
/opt/caelum
/usr/bin/caelum
/usr/bin/caelum-desktop
/usr/bin/caelum-engine
/usr/share/applications/{DESKTOP}
/usr/share/icons/hicolor/scalable/apps/caelum.svg
/usr/share/icons/hicolor/scalable/apps/caelum-symbolic.svg
/usr/share/doc/caelum
%license /usr/share/licenses/caelum
"#
    )
}

fn rpm(root: &Path, work: &Path) -> Result<String> {
    let rpm = work.join("rpm");
    for dir in ["BUILD", "BUILDROOT", "RPMS", "SOURCES", "SPECS", "SRPMS"] {
        fs::create_dir_all(rpm.join(dir))?;
    }
    let spec = rpm.join("SPECS/caelum.spec");
    fs::write(&spec, rpm_spec())?;
    run(Command::new("rpmbuild")
        .env("CAELUM_PAYLOAD", root)
        .current_dir(&rpm)
        .args([
            "--define",
            "_topdir %{getenv:PWD}",
            "--define",
            "_build_id_links none",
            "--define",
            "__os_install_post %{nil}",
            "-bb",
        ])
        .env("PWD", &rpm)
        .arg(spec))?;
    let result = files(&rpm.join("RPMS"))?
        .into_iter()
        .find(|p| p.extension().is_some_and(|e| e == "rpm"))
        .context("Missing built RPM.")?;
    let name = format!("caelum-{VERSION}-1.fedora43.x86_64.rpm");
    fs::rename(result, work.join(&name))?;
    Ok(name)
}

pub fn portable(work: &Path, label: &str, epoch: u64) -> Result<String> {
    let name = format!("{label}.tar.gz");
    // The staging tree inherits the builder's umask and file modification times.
    run(Command::new("tar").current_dir(work).args([
        "--sort=name",
        "--owner=0",
        "--group=0",
        "--numeric-owner",
        "--mode=u=rwX,go=rX",
        &format!("--mtime=@{epoch}"),
        "-czf",
        &name,
        label,
    ]))?;
    Ok(name)
}

#[cfg(unix)]
fn appdir_entries(root: &Path) -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    fs::set_permissions(root, fs::Permissions::from_mode(0o755))?;
    symlink(EXECUTABLE, root.join("AppRun"))?;
    symlink(
        format!("usr/share/applications/{DESKTOP}"),
        root.join(DESKTOP),
    )?;
    // The desktop still has the scalable icon in hicolor. File managers
    // reading the AppDir thumbnail expect a PNG, including via symlinks.
    let icon = root.join("caelum.png");
    fs::write(&icon, include_bytes!("../assets/icons/128x128.png"))?;
    fs::set_permissions(icon, fs::Permissions::from_mode(0o644))?;
    symlink("caelum.png", root.join(".DirIcon"))?;
    Ok(())
}

fn appimage(root: &Path, work: &Path) -> Result<String> {
    #[cfg(unix)]
    appdir_entries(root)?;
    let name = format!("Caelum-{VERSION}-x86_64.AppImage");
    run(Command::new(work.join("appimagetool"))
        .env("ARCH", "x86_64")
        .arg("--appimage-extract-and-run")
        .arg("--runtime-file")
        .arg(work.join("runtime-x86_64"))
        .arg(root)
        .arg(work.join(&name)))?;
    Ok(name)
}

// The running 0.5.8 updater re-reads these files after the package manager
// replaces it. Keep its build check working without shipping a Python runtime.
fn legacy_update(stage: &Path, target: &str, build: &str, rc: Option<&str>) -> Result<()> {
    let mut info = serde_json::json!({"version": VERSION, "build": build, "target": target});
    if let Some(rc) = rc.filter(|s| !s.is_empty()) {
        info["rc_number"] = rc.into();
    }
    let dir = stage.join("legacy-update");
    fs::create_dir(&dir)?;
    fs::write(dir.join("release.json"), serde_json::to_vec(&info)?)?;
    fs::write(
        dir.join("update-public.pem"),
        include_bytes!("../assets/update-public.pem"),
    )?;
    Ok(())
}

pub fn build(target: &str, stage: &Path, work: &Path, size: u64, epoch: u64) -> Result<String> {
    if target != "appimage" && env::var("CAELUM_RELEASE_TARGET").as_deref() == Ok(target) {
        let build = env::var("CAELUM_BUILD_ID")?;
        legacy_update(
            stage,
            target,
            &build,
            env::var("CAELUM_RC_NUMBER").ok().as_deref(),
        )?;
    }
    match target {
        "ubuntu-24.04" | "ubuntu-26.04" | "debian-12" => deb(target, stage, work, size, epoch),
        "arch" => arch(stage, work, size, epoch),
        "fedora-43" | "appimage" => {
            let mut payload_file = tempfile::tempfile_in(work)?;
            let mut archive = Builder::new(&mut payload_file);
            payload(&mut archive, stage, epoch, target)?;
            archive.into_inner()?;
            io::Seek::rewind(&mut payload_file)?;
            let root = work.join("AppDir");
            tar::Archive::new(payload_file).unpack(&root)?;
            if target == "fedora-43" {
                rpm(&root, work)
            } else {
                appimage(&root, work)
            }
        }
        _ => anyhow::bail!("Unsupported Linux distribution."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::collections::BTreeMap;
    use std::io::Read;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(target_os = "linux")]
    #[test]
    fn portable_archive_has_stable_modes_and_timestamps() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let stage = tmp.path().join("stage");
        fs::create_dir(&stage)?;
        fs::write(stage.join("caelum"), b"binary")?;
        fs::write(stage.join("LICENSE"), b"license")?;
        let pack = |mode: u32| -> Result<Vec<u8>> {
            fs::set_permissions(&stage, fs::Permissions::from_mode(mode))?;
            fs::set_permissions(stage.join("caelum"), fs::Permissions::from_mode(mode))?;
            fs::set_permissions(
                stage.join("LICENSE"),
                fs::Permissions::from_mode(mode & 0o666),
            )?;
            let name = portable(tmp.path(), "stage", 12)?;
            Ok(fs::read(tmp.path().join(name))?)
        };
        let first = pack(0o775)?;
        assert_eq!(first, pack(0o700)?);
        let mut archive = tar::Archive::new(GzDecoder::new(&first[..]));
        let mut entries = BTreeMap::new();
        for file in archive.entries()? {
            let file = file?;
            assert_eq!(file.header().mtime()?, 12);
            entries.insert(file.path()?.into_owned(), file.header().mode()?);
        }
        assert_eq!(entries[Path::new("stage")], 0o755);
        assert_eq!(entries[Path::new("stage/caelum")], 0o755);
        assert_eq!(entries[Path::new("stage/LICENSE")], 0o644);
        Ok(())
    }

    #[test]
    fn packages_declare_the_graphics_libraries_loaded_at_runtime() {
        // GPUI opens libwayland-egl.so.1 at first paint, so ldd misses it.
        for target in ["debian-12", "ubuntu-24.04", "ubuntu-26.04"] {
            let metadata = control(target, 1);
            assert!(
                metadata.contains("Recommends: libgl1-mesa-dri, mesa-vulkan-drivers | vulkan-icd")
            );
            assert!(
                metadata.lines().any(|line| {
                    line.starts_with("Depends: ")
                        && line.split(", ").any(|pkg| pkg == "libwayland-egl1")
                }),
                "{target}"
            );
        }
        assert!(rpm_spec().lines().any(|line| {
            line.starts_with("Requires: ") && line.split(", ").any(|pkg| pkg == "libwayland-egl")
        }));
    }

    #[cfg(unix)]
    #[test]
    fn appimage_exposes_the_launcher_and_a_png_thumbnail() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let desktop = root.join("usr/share/applications").join(DESKTOP);
        fs::create_dir_all(desktop.parent().unwrap())?;
        fs::write(
            &desktop,
            include_bytes!("../../packaging/io.caelum.Dictation.desktop"),
        )?;
        appdir_entries(root)?;
        assert_eq!(root.metadata()?.permissions().mode() & 0o777, 0o755);
        assert_eq!(
            root.join("caelum.png").metadata()?.permissions().mode() & 0o777,
            0o644
        );
        assert_eq!(fs::read_link(root.join("AppRun"))?, Path::new(EXECUTABLE));
        let entry = fs::read_to_string(root.join(DESKTOP))?;
        assert!(!entry.contains('\r'));
        assert!(entry.lines().any(|line| line == "Icon=caelum"));
        let icon = fs::read(root.join(".DirIcon"))?;
        assert!(icon.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&icon[16..24], &[0, 0, 0, 128, 0, 0, 0, 128]);
        Ok(())
    }

    #[test]
    fn pacman_directory_entries_end_in_slashes() -> Result<()> {
        let stage = tempfile::tempdir()?;
        fs::create_dir_all(stage.path().join("lib/caelum"))?;
        fs::write(stage.path().join("lib/caelum/caelum"), b"binary")?;
        let mut output = Builder::new(Vec::new());
        payload(&mut output, stage.path(), 12, "arch")?;
        let tar = output.into_inner()?;
        let mut saw_bin = false;
        for item in tar::Archive::new(&tar[..]).entries()? {
            let item = item?;
            let path = item.path_bytes();
            let dir = item.header().entry_type().is_dir();
            assert_eq!(path.ends_with(b"/"), dir, "{}", item.path()?.display());
            if dir {
                assert_eq!(item.header().mode()?, 0o755);
                saw_bin |= path.as_ref() == b"opt/caelum/bin/";
            }
        }
        assert!(saw_bin);
        Ok(())
    }

    #[test]
    fn debian_archive_has_one_executable_and_relocatable_launchers() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let stage = temp.path().join("stage");
        fs::create_dir_all(stage.join("lib/caelum"))?;
        fs::write(stage.join("lib/caelum/caelum"), b"binary")?;
        fs::write(stage.join("lib/caelum/libfoo.so"), b"runtime")?;
        fs::create_dir(stage.join("licenses"))?;
        fs::write(stage.join("licenses/LICENSE.txt"), b"license")?;
        fs::write(stage.join("licenses/THIRD_PARTY_NOTICES.txt"), b"notices")?;
        legacy_update(&stage, "debian-12", "123.2", Some("13"))?;
        let info: Value =
            serde_json::from_slice(&fs::read(stage.join("legacy-update/release.json"))?)?;
        assert_eq!(info["build"], "123.2");
        assert_eq!(info["target"], "debian-12");
        assert_eq!(info["version"], VERSION);
        assert_eq!(info["rc_number"], "13");
        let name = deb("debian-12", &stage, temp.path(), 2049, 12)?;
        let bytes = fs::read(temp.path().join(name))?;
        assert!(bytes.starts_with(b"!<arch>\n"));
        let mut rest = &bytes[8..];
        for name in ["debian-binary/", "control.tar.gz/", "data.tar.gz/"] {
            assert_eq!(std::str::from_utf8(&rest[..16])?.trim_end(), name);
            let len = std::str::from_utf8(&rest[48..58])?
                .trim()
                .parse::<usize>()?;
            let data = &rest[60..60 + len];
            rest = &rest[60 + len + len % 2..];
            if name == "debian-binary/" {
                assert_eq!(data, b"2.0\n");
            } else if name == "control.tar.gz/" {
                let mut tar = tar::Archive::new(GzDecoder::new(data));
                let mut control = String::new();
                tar.entries()?
                    .next()
                    .unwrap()?
                    .read_to_string(&mut control)?;
                assert!(control.contains("Installed-Size: 3\n"));
                assert!(control.contains(" libasound2, "));
                assert!(!control.contains("python"));
            } else {
                let mut tar = tar::Archive::new(GzDecoder::new(data));
                let mut entries = BTreeMap::new();
                for file in tar.entries()? {
                    let file = file?;
                    assert_eq!(file.header().uid()?, 0);
                    assert_eq!(file.header().mtime()?, 12);
                    entries.insert(
                        file.path()?.into_owned(),
                        (
                            file.header().mode()?,
                            file.link_name()?.map(|p| p.into_owned()),
                        ),
                    );
                }
                assert_eq!(entries[Path::new("opt/caelum/bin")], (0o755, None));
                assert_eq!(entries[Path::new("usr/bin")], (0o755, None));
                assert_eq!(entries[Path::new(EXECUTABLE)], (0o755, None));
                for name in ["release.json", "update-public.pem"] {
                    assert_eq!(
                        entries[&Path::new("opt/caelum/lib/caelum").join(name)],
                        (0o644, None)
                    );
                }
                assert_eq!(
                    entries[Path::new("opt/caelum/bin/libfoo.so")],
                    (0o644, None)
                );
                let licenses = Path::new("usr/share/licenses/caelum");
                for name in ["LICENSE.txt", "THIRD_PARTY_NOTICES.txt"] {
                    assert!(entries.contains_key(&licenses.join(name)));
                }
                assert_eq!(
                    entries[Path::new("usr/share/doc/caelum/copyright")]
                        .1
                        .as_deref(),
                    Some(Path::new("../../licenses/caelum/LICENSE.txt"))
                );
                for name in COMMANDS {
                    assert_eq!(
                        entries[&Path::new("usr/bin").join(name)].1.as_deref(),
                        Some(Path::new("../../opt/caelum/bin/caelum"))
                    );
                }
            }
        }
        assert!(rest.is_empty());
        Ok(())
    }
}
