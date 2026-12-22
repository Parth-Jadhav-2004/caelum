export function unsupportedPlatform(platform, userAgent, hints) {
  const system = platform + " " + userAgent;
  // Mobile identifiers can also contain "Linux" or "like Mac OS X".
  if (/Android/i.test(system)) return "Android";
  if (/CrOS|Chrome OS/i.test(system)) return "ChromeOS";
  if (/iPad/i.test(system)) return "iPadOS";
  if (/iPhone|iPod|\biOS\b/i.test(system)) return "iOS";
  if (/MacIntel|MacPPC|Macintosh|Mac OS|macOS/i.test(system)) return "macOS";
  if (hints?.architecture && hints.architecture !== "x86") return "this processor";
  if (/arm|aarch64|riscv|ppc|s390|i[3-6]86|\bx86\b/i.test(system)) return "this processor";
  const ubuntu = system.match(/Ubuntu[ /-]+(\d{2})\.(\d{2})/i);
  if (ubuntu && Number(ubuntu[1] + ubuntu[2]) < 2404) return ubuntu[0];
  return null;
}

// Browser identifiers often omit the Linux distribution or version.
export function packageChoices(packages, platform, userAgent, hints) {
  const system = platform + " " + userAgent;
  if (unsupportedPlatform(platform, userAgent, hints)) return [];
  // A reduced Chromium UA can report x64 on ARM. Wait for explicit client
  // hints when available and leave the picker empty if access is denied.
  if (hints !== undefined) {
    if (hints?.architecture !== "x86" || hints.bitness !== "64") return [];
  } else if (!/\b(?:x86_64|x64|amd64)\b/i.test(system)) return [];
  if (/Windows|Win32/i.test(system)) {
    if (/Linux|Ubuntu|Debian|Fedora|\bArch\b/i.test(system)) return [];
    return packages.filter(p => p.manager === "exe");
  }
  const distros = system.toLowerCase().replace(/arch[ -]?linux/g, "arch")
    .match(/\b(?:ubuntu|debian|fedora|arch)\b/g);
  if (new Set(distros).size > 1) return [];
  const ubuntu = system.match(/Ubuntu[ /-]+(\d{2})\.(\d{2})\b/i);
  const debian = system.match(/Debian[ /-]+(\d+)\b/i);
  const fedora = system.match(/Fedora[ /-]+(\d+)\b/i);
  if (ubuntu) return packages.filter(p => p.id === "ubuntu-" + ubuntu[1] + ubuntu[2]);
  if (debian) return packages.filter(p => p.id === "debian-" + debian[1]);
  if (fedora) return packages.filter(p => p.manager === "dnf" && p.name === "Fedora " + fedora[1]);
  if (/\bArch(?:[ -]?Linux)?\b/i.test(system)) return packages.filter(p => p.id === "arch");
  return [];
}


export function menuChoices(packages, matches) {
  const ubuntu = matches.length === 1 && matches[0].id.startsWith("ubuntu-") ? matches[0] :
    packages.filter(p => p.id.startsWith("ubuntu-"))
    .sort((a, b) => b.id.localeCompare(a.id, undefined, { numeric: true }))[0];
  const preferred = new Set(matches.map(p => p.id));
  const ordered = packages.filter(p => !p.id.startsWith("ubuntu-") || p.id === ubuntu?.id)
    .sort((a, b) => Number(preferred.has(b.id)) - Number(preferred.has(a.id)));
  return { ordered, preferred };
}
