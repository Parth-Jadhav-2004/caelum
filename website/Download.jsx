import React, { useEffect, useState } from "react";
import { Download } from "lucide-react";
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
  const [open, setOpen] = useState(false);
  const matches = release && platform ? packageChoices(release.packages, ...platform) : [];
  const detected = matches.length === 1 ? matches[0] : null;
  const unsupported = platform && unsupportedPlatform(...platform);
  return (
    <>
      <div className="actions">
        {!release ? (
          <span role="status">Downloads are unavailable.</span>
        ) : detected ? (
          <a className="btn primary" href={detected.url} download={detected.file}>
            <Download size={19} /> Download Caelum
          </a>
        ) : (
          <button className="btn primary" disabled={!platform} aria-expanded={open}
            aria-controls="packages" onClick={() => setOpen(!open)}>
            <Download size={19} /> Download Caelum
          </button>
        )}
        {children}
      </div>
      {release && !detected && (
        <div id="packages" hidden={!open}>
          {unsupported && <div>No build for {unsupported}.</div>}
          Choose an x86-64 package
          <div className="package-links">
            {release.packages.map(p => (
              <a key={p.id} href={p.url} download={p.file}>{p.name}</a>
            ))}
          </div>
          {guideInfo.appImage}
        </div>
      )}
    </>
  );
}
