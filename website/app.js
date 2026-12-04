import "./demo.js?v=16";
import { packageChoices, populateDownloads, unsupportedPlatform } from "./downloads.js?v=16";
import { validateRelease } from "./release.js";

const distroSelect = document.querySelector("#distro");
const releaseLink = document.querySelector("#release-link");
const installCommand = document.querySelector("#install-command");
const packageChecksum = document.querySelector("#package-checksum");
const packageHash = document.querySelector("#package-hash");
const checksumLink = document.querySelector("#checksum-link");
const checksumNote = document.querySelector("#checksum-note");
const distroInfo = document.querySelector("#distro-info");
const installInstructions = document.querySelector("#install-instructions");
let release;
function applyDistro(value) {
  const distribution = release?.packages.find((item) => item.id === value);
  document.querySelector("#copy-status").textContent = "";
  if (!distribution) {
    releaseLink.removeAttribute("href");
    releaseLink.setAttribute("aria-disabled", "true");
    releaseLink.textContent = "Choose a verified package above";
    distroInfo.textContent = "Choose a package to see its download and installation details.";
    installInstructions.hidden = true;
    installCommand.textContent = "";
    packageChecksum.hidden = true;
    packageHash.textContent = "";
    checksumLink.hidden = true;
    checksumLink.removeAttribute("href");
    checksumNote.hidden = true;
    return;
  }
  distroInfo.textContent = `${distribution.name} · x86-64 · ${(distribution.size / 1_000_000).toFixed(1)} MB`;
  releaseLink.href = distribution.url;
  releaseLink.removeAttribute("aria-disabled");
  releaseLink.textContent = `Download ${release.version} for ${distribution.name} ↓`;
  installCommand.textContent = distribution.command;
  installInstructions.hidden = !distribution.command;
  packageHash.textContent = distribution.sha256;
  packageChecksum.hidden = false;
  checksumLink.href = release.checksumsUrl;
  checksumLink.hidden = false;
  checksumNote.hidden = false;
}
async function loadRelease() {
  try {
    const response = await fetch("./release.json", { cache: "no-cache" });
    if (!response.ok) throw new Error("Release manifest unavailable");
    release = validateRelease(await response.json());
    document.querySelectorAll("[data-release-label]").forEach((item) => {
      item.textContent = `Caelum ${release.version} · Stable release`;
    });
    distroSelect.replaceChildren(new Option("Choose a published package", ""));
    const groups = new Map();
    for (const item of release.packages) {
      const os = item.manager === "exe" ? "Windows" : "Linux";
      if (!groups.has(os)) {
        const group = document.createElement("optgroup");
        group.label = os;
        groups.set(os, group);
        distroSelect.append(group);
      }
      groups.get(os).append(new Option(item.name, item.id));
    }
    distroSelect.disabled = false;
    const platform = navigator.userAgentData?.platform || navigator.platform;
    const matches = packageChoices(release.packages, platform, navigator.userAgent);
    populateDownloads(release, matches, unsupportedPlatform(platform, navigator.userAgent));
    const requested = new URLSearchParams(location.search).get("download");
    distroSelect.value = requested ?? (matches.length === 1 ? matches[0].id : "");
    applyDistro(distroSelect.value);

  } catch {
    distroSelect.disabled = true;
    applyDistro("");
    distroInfo.textContent =
      "Downloads remain unavailable until signed package information can be verified.";
  }
}
distroSelect.addEventListener("change", () => applyDistro(distroSelect.value));
document.querySelector("#copy-install").addEventListener("click", async () => {
  const status = document.querySelector("#copy-status");
  try {
    await navigator.clipboard.writeText(installCommand.textContent);
    status.textContent = "Copied";
  } catch {
    status.textContent = "Select the command to copy it manually.";
    installCommand.focus();
  }
});
void loadRelease();
