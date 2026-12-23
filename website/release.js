// The generated manifest is the only source of release versions and package names.
const repository = "https://github.com/Parth-Jadhav-2004/caelum";
// Both the 0.5.9 cutover and the restarted 0.1 series use the native desktop.
export function desktopGuide(release) {
  const [major, minor, patch] = (release?.version ?? "0.0.0").split(".").map(Number);
  const nativeDesktop = major > 0 || minor === 1 || minor > 5 || (minor === 5 && patch >= 9);
  return {
    nativeDesktop,
    installer: release?.packages.find(item => item.manager === "exe")?.file,
    microphoneTab: nativeDesktop ? "Advanced" : "General",
    appImage: nativeDesktop
      ? "AppImage needs an Ubuntu 24.04-compatible system."
      : "AppImage needs an Ubuntu 24.04-compatible system with WebKitGTK 4.1 and PortAudio.",
  };
}

export function validateRelease(data) {
  if (
    !data ||
    !/^\d+\.\d+\.\d+$/.test(data.version) ||
    !Array.isArray(data.packages) ||
    !data.packages.length
  ) {
    throw new Error("No stable packages are available");
  }
  const base = `${repository}/releases/download/v${data.version}/`;
  if (
    data.releaseUrl !== `${repository}/releases/tag/v${data.version}` ||
    data.checksumsUrl !== `${base}SHA256SUMS`
  ) {
    throw new Error("Unexpected release location");
  }
  const ids = new Set();
  const packages = data.packages.map((item) => {
    if (
      !item ||
      !/^[a-z0-9-]+$/.test(item.id) ||
      ids.has(item.id) ||
      typeof item.name !== "string" ||
      !item.name.trim() ||
      !/^[0-9a-f]{64}$/.test(item.sha256) ||
      !Number.isSafeInteger(item.size) ||
      item.size <= 0 ||
      !["apt", "dnf", "pacman", "appimage", "exe"].includes(item.manager) ||
      typeof item.file !== "string" ||
      !/^[a-zA-Z0-9_.-]+$/.test(item.file) ||
      !item.file.startsWith(
        `caelum${item.manager === "apt" ? "_" : "-"}${data.version}-`,
      )
    ) {
      throw new Error("Invalid package entry");
    }
    const extension = {
      apt: "_amd64.deb",
      dnf: ".x86_64.rpm",
      pacman: "-x86_64.pkg.tar.zst",
      exe: "-x64-setup.exe",
      appimage: "-x86_64.AppImage",
    }[item.manager];
    if (!item.file.endsWith(extension))
      throw new Error("Unexpected package architecture");
    ids.add(item.id);
    return {
      ...item,
      url: base + item.file,
      command:
        item.manager === "exe" ? null :
        item.manager === "appimage" ? `chmod +x ./${item.file} && ./${item.file}` :
        item.manager === "pacman"
          ? `sudo pacman -U ${item.file}`
          : `sudo ${item.manager} install ./${item.file}`,
    };
  });
  return { ...data, packages };
}
