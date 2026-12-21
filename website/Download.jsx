import { Primitive } from "@radix-ui/react-primitive";
import React, { useEffect, useState } from "react";
import { Download, Copy } from "lucide-react";
import { desktopGuide, validateRelease } from "./release";
import { packageChoices, unsupportedPlatform } from "./downloads";
import manifest from "./release.json";

function readRelease() {
  try {
    return validateRelease(manifest);
  } catch {
    return null;
  }
}
const release = readRelease();
export const stableVersion = release?.version;
export const guideInfo = desktopGuide(release);
export const { nativeDesktop } = guideInfo;
function CopyLine({ label, value }) {
  const [state, set] = useState("");
  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      set("Copied");
    } catch {
      set("Select text to copy");
    }
  }
  return (
    <div className="copy">
      <div>
        {label}
        <Primitive.button onClick={copy} aria-label={"Copy " + label}>
          {state || <Copy size={16} />}
        </Primitive.button>
      </div>
      <code>{value}</code>
    </div>
  );
}

function usePlatform() {
  const [platform, setPlatform] = useState(null);
  useEffect(() => {
    let active = true;
    async function detect() {
      let hints;
      if (navigator.userAgentData?.getHighEntropyValues) {
        try {
          hints = await navigator.userAgentData.getHighEntropyValues(["architecture", "bitness"]);
        } catch {
          hints = null;
        }
      }
      if (active) setPlatform([navigator.platform, navigator.userAgent, hints]);
    }
    detect();
    return () => { active = false; };
  }, []);
  return platform;
}

export function useDownload() {
  const platform = usePlatform();
  const matches = platform && release ? packageChoices(release.packages, ...platform) : [];
  return {
    detected: matches.length === 1 ? matches[0] : null,
    unsupported: platform && unsupportedPlatform(...platform),
  };
}

export default function Installer({ detected, children }) {
  function choosePackage() {
    const panel = document.getElementById("packages");
    panel.open = true;
    panel.querySelector("select").focus({ preventScroll: true });
    panel.scrollIntoView({ block: "center" });
  }
  return (
    <div className="actions">
      {!release ? (
        <span role="status">Verified downloads are unavailable.</span>
      ) : detected ? (
        <a className="btn primary" href={detected.url} download={detected.file}>
          <Download size={19} /> Download Caelum
        </a>
      ) : (
        <button className="btn primary" aria-controls="packages" onClick={choosePackage}>
          <Download size={19} /> Download Caelum
        </button>
      )}
      {children}
    </div>
  );
}

export function Packages({ detected, unsupported }) {
  const [selection, setSelection] = useState(null);
  if (!release) return null;
  const item = selection === null ? detected : release.packages.find(p => p.id === selection);
  return (
    <details id="packages" className="downloads">
      <summary>All packages and checksums</summary>
      {unsupported && <div>No build for {unsupported}.</div>}
      <label>
        Package for x86-64
        <select value={item?.id || ""} onChange={e => setSelection(e.target.value)}>
          <option value="" disabled>Choose a package</option>
          {release.packages.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      </label>
      {item?.manager === "exe"
        ? "The unsigned installer may trigger SmartScreen. "
        : guideInfo.appImage + " "}
      <a href={item?.manager === "exe" ? "/docs/windows/" : item ? "/docs/linux/" : "/docs/"}>Installation guide</a>
      {item && (
        <div key={item.id}>
          <div>{item.file}</div>
          <CopyLine value={item.sha256} label="Signed SHA-256" />
          {item.command && <CopyLine value={item.command} label="Install command" />}
          <a href={item.url} download={item.file}><Download size={16} /> Download {item.name}</a>
        </div>
      )}
    </details>
  );
}
