import { newTab } from "./navigation";
import { Primitive } from "@radix-ui/react-primitive";
import React, { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as Select from "@radix-ui/react-select";
import { Download, ChevronDown, X, Copy, Check } from "lucide-react";
import { validateRelease } from "./release";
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
const [major, minor, patch] = (stableVersion || "0.0.0").split(".").map(Number);
// The native desktop cutover is scheduled for 0.5.9.
export const nativeDesktop = major > 0 || minor > 5 || (minor === 5 && patch >= 9);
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

function Packages() {
  const data = navigator.userAgentData;
  const [hints, setHints] = useState(data?.getHighEntropyValues ? null : undefined);
  useEffect(() => {
    if (!data?.getHighEntropyValues) return;
    data.getHighEntropyValues(["architecture", "bitness"]).then(setHints, () => setHints(null));
  }, [data]);
  const platform = [navigator.platform, navigator.userAgent, hints];
  const unsupported = unsupportedPlatform(...platform);
  const [selected, set] = useState();
  const item = selected ?? packageChoices(release.packages, ...platform)[0];
  return (
    <>
      <Dialog.Description>
        {unsupported ? "No build for " + unsupported + ". " : ""}
        Caelum {release.version} supports x86-64 Windows and Linux. Match your
        distribution and version. AppImage needs an Ubuntu 24.04-compatible
        system with WebKitGTK 4.1 and PortAudio.{" "}
        <a href={item?.manager === "exe" ? "/docs/windows/" : item ? "/docs/linux/" : "/docs/"}>Installation guide</a>
      </Dialog.Description>
      <Select.Root
        value={item?.id || ""}
        onValueChange={(id) => set(release.packages.find((p) => p.id === id))}
      >
        <Select.Trigger className="select" aria-label="Package">
          <Select.Value placeholder="Choose a package" />
          <ChevronDown size={18} />
        </Select.Trigger>
        <Select.Portal>
          <Select.Content className="options" position="popper" sideOffset={4}>
            <Select.Viewport>
              {release.packages.map((p) => (
                <Select.Item key={p.id} value={p.id}>
                  <Select.ItemText>{p.name}</Select.ItemText>
                  <Select.ItemIndicator>
                    <Check size={16} />
                  </Select.ItemIndicator>
                </Select.Item>
              ))}
            </Select.Viewport>
          </Select.Content>
        </Select.Portal>
      </Select.Root>
      {item && (
        <div key={item.id}>
          <p>
            {item.file} · {(item.size / 1048576).toFixed(1)} MiB
          </p>
          <CopyLine value={item.sha256} label="Signed SHA-256" />
          {item.manager === "exe" && (
            <p>
              The Windows installer is unsigned, so SmartScreen may warn you.
              Check the file’s SHA-256 against{" "}
              <a href={release.checksumsUrl} {...newTab}>SHA256SUMS</a> before
              opening it. Only if the hash matches and you trust the source,
              choose <strong>More info</strong> then <strong>Run anyway</strong>.
            </p>
          )}
          {item.command && (
            <CopyLine value={item.command} label="Install command" />
          )}
          <Primitive.a className="btn primary" href={item.url} {...newTab}>
            <Download size={18} />
            Download {item.name}
          </Primitive.a>
        </div>
      )}
    </>
  );
}

export default function Installer({ children }) {
  return (
    <Dialog.Root>
      <Dialog.Trigger className="btn primary">
        <Download size={19} />
        {children}
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Overlay className="shade" />
        <Dialog.Content className="modal">
          <Dialog.Close aria-label="Close">
            <X />
          </Dialog.Close>
          <Dialog.Title>Download Caelum</Dialog.Title>
          {release ? (
            <Packages />
          ) : (
            <Dialog.Description>
              Verified downloads are unavailable.
            </Dialog.Description>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
