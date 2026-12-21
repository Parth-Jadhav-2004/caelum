import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { desktopGuide, validateRelease } from "./release.js";
import { menuChoices, packageChoices, unsupportedPlatform } from "./downloads.js";
const manifest = JSON.parse(
  readFileSync(new URL("./release.json", import.meta.url)),
);
// Selection depends on the package ID and manager. The published inventory
// can legitimately omit any target whose download could not be verified.
const selectionPackages = [
  { id: "appimage", manager: "appimage" },
  { id: "windows", manager: "exe" },
  { id: "ubuntu-2404", manager: "apt" },
  { id: "ubuntu-2604", manager: "apt" },
  { id: "debian-12", manager: "apt" },
  { id: "arch", manager: "pacman" },
  { id: "fedora", name: "Fedora 43", manager: "dnf" },
];

for (const [platform, agent, expected] of [
  ["Linux x86_64", "Ubuntu", null],
  ["Linux x86_64", "Ubuntu/22.04", null],
  ["Linux x86_64", "Ubuntu/24.04", "ubuntu-2404"],
  ["Linux x86_64", "Ubuntu/26.04", "ubuntu-2604"],
  ["Linux x86_64", "Linux", null],
  ["Linux x86_64", "Debian/12", "debian-12"],
  ["Linux x86_64", "Fedora/43", "fedora"],
  ["Linux x86_64", "Arch Linux", "arch"],
  ["Linux x86_64", "Arch", "arch"],
  ["Linux x86_64", "Ubuntu/24.04 Debian/12", null],
  ["Win32", "Arch x64", null],
  ["Win32", "Windows NT 10.0; Win64; x64", "windows"],
  ["Win32", "Windows NT 10.0", null],
  ["Win32", "Windows NT 10.0; ARM64; x64", null],
  ["Win32", "Linux x86_64 Ubuntu/24.04", null],
  ["Linux x86_64", "Windows NT 10.0", null],
  ["Linux aarch64", "Ubuntu/24.04", null],
  ["Linux", "Ubuntu/24.04", null],
  ["Linux x86_64", "Fedora/42", null],
  ["MacIntel", "Macintosh", null],
  ["Linux armv8l", "Linux; Android", null],
]) {
  test(`package selection and compact menu for ${agent}`, () => {
    const packages = selectionPackages;
    const matches = packageChoices(packages, platform, agent);
    const expectedIds = expected ? [expected] : [];
    assert.deepEqual(matches.map(p => p.id), expectedIds);

    const { ordered, preferred } = menuChoices(packages, matches);
    assert.deepEqual([...preferred], expectedIds);
    const compactUbuntu = expected === "ubuntu-2404" ? "ubuntu-2404" : "ubuntu-2604";
    const otherIds = packages.map(p => p.id).filter(id =>
      id !== expected && (!id.startsWith("ubuntu-") || id === compactUbuntu));
    assert.deepEqual(ordered.map(p => p.id), [...expectedIds, ...otherIds]);
  });
}

test("client hints must confirm x64 even when the Windows UA reports x64", () => {
  const agent = "Windows NT 10.0; Win64; x64";
  const choices = hints => packageChoices(selectionPackages, "Win32", agent, hints);
  for (const hints of [null, {}, { architecture: "x86" }, { architecture: "x86", bitness: "32" },
    { architecture: "arm", bitness: "64" }]) {
    assert.deepEqual(choices(hints), []);
  }
  assert.equal(choices({ architecture: "x86", bitness: "64" })[0].id, "windows");
});

test("missing exact targets never fall back to another package", () => {
  const partial = selectionPackages.filter(p => p.id !== "ubuntu-2404");
  assert.deepEqual(packageChoices(partial, "Linux x86_64", "Ubuntu/24.04"), []);
});

test("every published package has a matching version, architecture, URL and install command", () => {
  const release = validateRelease(manifest);
  assert.equal(release.packages.length, manifest.packages.length);
  for (const item of release.packages) {
    assert.ok(item.url.includes(`/v${release.version}/${item.file}`));
    if (item.manager === "exe") {
      assert.equal(item.command, null);
      continue;
    }
    if (item.manager === "appimage") {
      assert.equal(item.command, `chmod +x ./${item.file} && ./${item.file}`);
      continue;
    }
    assert.ok(item.command.startsWith(`sudo ${item.manager} `));
    assert.ok(item.command.endsWith(item.file));
    assert.ok(item.manager === "pacman" || item.command.includes("install ./"));
  }
  assert.equal(
    release.packages.some((item) => item.id === "debian-13"),
    false,
  );
});

test("missing, prerelease, mismatched, unsafe and ambiguous data fail closed", () => {
  for (const invalid of [
    null,
    {},
    { ...manifest, version: "0.5.0-beta.1" },
    { ...manifest, packages: [] },
    { ...manifest, releaseUrl: "https://example.com" },
    { ...manifest, checksumsUrl: "https://example.com/SHA256SUMS" },
    { ...manifest, packages: [manifest.packages[0], manifest.packages[0]] },
  ]) {
    assert.throws(() => validateRelease(invalid));
  }
  for (const replacement of [
    { file: "caelum_0.3.0-1_ubuntu-24.04_amd64.deb" },
    { file: "caelum_0.4.2-1_ubuntu-24.04_arm64.deb" },
    { file: "../../package.deb" },
    { manager: "sh" },
    { size: 0 },
    { sha256: "invalid" },
    { name: "" },
  ]) {
    assert.throws(() =>
      validateRelease({
        ...manifest,
        packages: [{ ...manifest.packages[0], ...replacement }],
      }),
    );
  }
});

test("published desktop assets use versioned filenames and platform install instructions", () => {
  const desktop = [
    { id: "appimage", manager: "appimage", file: "caelum-0.5.0-x86_64.AppImage" },
    { id: "windows", manager: "exe", file: "caelum-0.5.0-x64-setup.exe" },
  ];
  const base = "https://github.com/Parth-Jadhav-2004/caelum/releases";
  const { packages } = validateRelease({
    version: "0.5.0",
    releaseUrl: base + "/tag/v0.5.0",
    checksumsUrl: base + "/download/v0.5.0/SHA256SUMS",
    packages: desktop.map((item) => ({ ...item, name: item.id, size: 123, sha256: "a".repeat(64) })),
  });
  assert.equal(packages[0].command, `chmod +x ./${desktop[0].file} && ./${desktop[0].file}`);
  assert.equal(packages[1].command, null);
});

test("known unsupported platforms are named without recommending an installer", () => {
  for (const [platform, agent, expected] of [
    ["macOS", "", "macOS"],
    ["MacIntel", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", "macOS"],
    ["Linux armv8l", "Mozilla/5.0 (Linux; Android 15)", "Android"],
    ["iPhone", "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)", "iOS"],
    ["iPad", "Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X)", "iPadOS"],
    ["Linux x86_64", "Mozilla/5.0 (X11; CrOS x86_64)", "ChromeOS"],
    ["FreeBSD", "", null],
    ["", "", null],
  ]) {
    assert.equal(unsupportedPlatform(platform, agent), expected);
    assert.deepEqual(packageChoices(selectionPackages, platform, agent), []);
  }
});

test("only the stable inventory switches the desktop guides at 0.5.9", () => {
  function guide(version) {
    const base = "https://github.com/Parth-Jadhav-2004/caelum/releases";
    return desktopGuide(validateRelease({
      version,
      releaseUrl: base + "/tag/v" + version,
      checksumsUrl: base + "/download/v" + version + "/SHA256SUMS",
      packages: [{
        id: "windows", manager: "exe", name: "Windows x64",
        file: `caelum-${version}-x64-setup.exe`, size: 123, sha256: "a".repeat(64),
      }],
    }));
  }
  const stable = guide("0.5.8");
  assert.equal(stable.nativeDesktop, false);
  assert.equal(stable.microphoneTab, "General");
  assert.match(stable.appImage, /WebKitGTK/);
  assert.equal(stable.installer, "caelum-0.5.8-x64-setup.exe");
  for (const version of ["0.5.9", "0.5.10", "0.6.0", "1.0.0"]) {
    const native = guide(version);
    assert.equal(native.nativeDesktop, true);
    assert.equal(native.microphoneTab, "Advanced");
    assert.doesNotMatch(native.appImage, /WebKitGTK/);
    assert.equal(native.installer, `caelum-${version}-x64-setup.exe`);
  }
});
