import { newTab } from "./navigation";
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

export default function Installer({ children }) {
  const platform = usePlatform();
  const [expanded, setExpanded] = useState(false);
  const [selection, setSelection] = useState(null);
  const matches = platform && release ? packageChoices(release.packages, ...platform) : [];
  const detected = matches.length === 1 ? matches[0] : null;
  const item = selection === null ? detected : release?.packages.find(p => p.id === selection);
  const unsupported = platform && unsupportedPlatform(...platform);
  const toggle = (
    <button
      className={item ? "package-toggle" : "btn primary"}
      aria-controls="packages"
      aria-expanded={expanded}
      onClick={() => {
        if (!item) setSelection("");
        setExpanded(!expanded);
      }}
    >
      {!item && <Download size={19} />}
      {item ? "All packages and checksums" : "Choose a download"}
    </button>
  );
  return (
    <>
      <div className="actions">
        {!release ? (
          <span role="status">Verified downloads are unavailable.</span>
        ) : item ? (
          <a className="btn primary" href={item.url} download={item.file}>
            <Download size={19} />
            Download Caelum {stableVersion}
          </a>
        ) : toggle}
        {children}
      </div>
      {release && (
        <div className="downloads">
          {item ? (
            <div>{item.name} ? {(item.size / 1048576).toFixed(1)} MiB ? {toggle}</div>
          ) : (
            <div>{unsupported ? "No build for " + unsupported + ". " : ""}For x86-64 Windows and Linux</div>
          )}
          {item?.manager === "exe" && (
            <div>Unsigned installer. SmartScreen may warn you. Verify the{" "}
              <a href={release.checksumsUrl} {...newTab}>SHA-256</a> before opening.{" "}
              <a href="/docs/windows/">Windows guide</a>
            </div>
          )}
          <div id="packages" hidden={!expanded}>
            <label>
              Package for x86-64
              <select value={item?.id || ""} onChange={e => setSelection(e.target.value)}>
                <option value="" disabled>Choose a package</option>
                {release.packages.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
              </select>
            </label>
            {item?.manager !== "exe" && guideInfo.appImage}{" "}
            <a href={item?.manager === "exe" ? "/docs/windows/" : item ? "/docs/linux/" : "/docs/"}>Installation guide</a>
            {item && (
              <div key={item.id}>
                <div>{item.file}</div>
                <CopyLine value={item.sha256} label="Signed SHA-256" />
                {item.command && <CopyLine value={item.command} label="Install command" />}
              </div>
            )}
          </div>
        </div>
      )}
    </>
  );
}
