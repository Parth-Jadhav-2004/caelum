//! Private OpenBLAS binaries shipped with the pinned speech runtime. The
//! archive is verified before extraction. Keep the original ELF rpaths and
//! verify the exact files again before loading code for Whisper.
use anyhow::{Result, ensure};
use std::path::{Path, PathBuf};

#[cfg(windows)]
pub const LIBRARIES: &[(&str, &str)] = &[(
    "libscipy_openblas64_-ed4f167a5330424524f45258e7ca2c8d.dll",
    "ed4f167a5330424524f45258e7ca2c8d7f03c0cba1f30ee4985553ac1f88ecf8",
)];

#[cfg(target_os = "linux")]
pub const LIBRARIES: &[(&str, &str)] = &[
    (
        "libscipy_openblas64_-f48b354e.so",
        "432e1c1739731468ba305771af96773939e43016643e2d630f58cb45b6670e96",
    ),
    (
        "libgfortran-83c28eba-468e71e5.so.5.0.0",
        "a6a368328d02a5d8a149746f13f6268f8cc9192df5c18777b25c3c9b5ef52160",
    ),
    (
        "libquadmath-2284e583-a9307bba.so.0.0.0",
        "6bc3069003caec1f075be3c51ae8355332f081fa9465910c4b5724e7fe7d8ad4",
    ),
];

pub fn verified_path(dir: &Path) -> Result<PathBuf> {
    ensure!(
        dir.is_absolute(),
        "The Whisper runtime needs an absolute path."
    );
    for &(name, expected) in LIBRARIES {
        let path = dir.join(name);
        ensure!(
            path.symlink_metadata().is_ok_and(|m| m.is_file())
                && crate::models::sha256(&path)? == expected,
            "Missing or damaged Whisper math library. Reinstall Caelum."
        );
    }
    Ok(dir.join(LIBRARIES[0].0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lookalike_library_cannot_be_loaded() {
        let dir = tempfile::tempdir().unwrap();
        assert!(verified_path(dir.path()).is_err());
        std::fs::write(dir.path().join(LIBRARIES[0].0), b"wrong file").unwrap();
        assert!(verified_path(dir.path()).is_err());
        assert!(verified_path(Path::new(".")).is_err());
    }
}
