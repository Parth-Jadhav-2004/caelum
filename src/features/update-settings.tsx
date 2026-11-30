import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { RefreshCw } from "lucide-react";
import { version } from "../../package.json";
import { ipc, errorText, type Config } from "@/lib/ipc";
import { action, Confirm } from "@/components/common";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { useApp } from "@/stores/app";
import { Choice, Row } from "./settings";

export function UpdateSettings({
  config,
  change,
  saving,
}: {
  config: Config;
  saving: boolean;
  change: (next: Config) => void;
}) {
  const channel = config.desktop.update_channel;
  const update = useApp(({ updateNotice }) =>
    updateNotice?.channel === channel && !updateNotice.queued ? updateNotice.version : null,
  );
  function setUpdate(version: string | null) {
    useApp.setState(({ updateNotice }) => ({
      updateNotice: version ? { channel, version } : updateNotice?.channel === channel ? null : updateNotice,
    }));
  }
  const pending = useQuery({
    queryKey: ["updates.pending", channel],
    enabled: !saving,
    queryFn: () => ipc("updates.pending", {}),
  });
  const windows = /Windows/i.test(navigator.userAgent);
  const hasPending = !!pending.data && pending.data.state !== "installed";
  const queuedVersion =
    pending.data?.state === "queued" ? pending.data.version : null;
  const installAction = windows ? "Open installer" : "Update & restart";
  const [updateChecking, setUpdateChecking] = useState(false),
    [updateStatus, setUpdateStatus] = useState(""),
    [confirmVersion, setConfirmVersion] = useState<string | null>(null);
  async function checkUpdates() {
    setUpdateChecking(true);
    setUpdateStatus("Checking for updates…");
    try {
      const found = await ipc("updates.check", {});
      if (found?.installed) {
        setUpdate(null);
        setUpdateStatus(
          `You’re running the published Stable build of Caelum ${found.version}.`,
        );
        return;
      }
      setUpdate(found?.version ?? null);
      setUpdateStatus(
        found
          ? `Version ${found.version} is available.`
          : channel === "nightly"
            ? "No newer Nightly or Stable release."
            : "No newer stable release.",
      );
      return found?.version;
    } catch (error) {
      setUpdate(null);
      setUpdateStatus(errorText(error));
    } finally {
      setUpdateChecking(false);
    }
  }
  return (
    <>
      <Row
        title="Update channel"
        detail="Nightly includes published release candidates."
      >
        <Choice
          label="Update channel"
          value={channel}
          items={[
            ["stable", "Stable"],
            ["nightly", "Nightly"],
          ]}
          change={(update_channel) =>
            change({
              ...config,
              desktop: { ...config.desktop, update_channel },
            })
          }
        />
      </Row>
      <Row
        title={`Caelum ${version}`}
        detail={
          hasPending
            ? queuedVersion
              ? update && queuedVersion !== update
                ? `Caelum ${queuedVersion} is queued. Discard it to review Caelum ${update}.`
                : `Caelum ${queuedVersion} is queued.`
              : "Discard the unverified download to check again."
            : update
              ? `Version ${update} available`
              : "Caelum verifies updates against a signed release manifest."
        }
      >
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            disabled={
              saving || updateChecking || (hasPending && !queuedVersion)
            }
            onClick={() => {
              if (update || hasPending) {
                setConfirmVersion(queuedVersion ?? update);
                return;
              }
              void checkUpdates();
            }}
          >
            <RefreshCw />
            {update || hasPending ? installAction : "Check updates"}
          </Button>
          <Button
            variant="ghost"
            onClick={() => void action(() => invoke("open_releases"))}
          >
            View releases
          </Button>
          {hasPending && (
            <Button
              variant="ghost"
              onClick={() => {
                void action(
                  async () => {
                    await ipc("updates.discard", {});
                    if (useApp.getState().updateNotice?.queued) setUpdate(null);
                  },
                  "Update removed.",
                ).then(() => pending.refetch());
              }}
            >
              Discard
            </Button>
          )}
        </div>
      </Row>
      <Row title="Check updates when Caelum opens">
        <Switch
          aria-label="Check updates on launch"
          checked={config.desktop.check_updates}
          onCheckedChange={(v) =>
            change({
              ...config,
              desktop: { ...config.desktop, check_updates: v },
            })
          }
        />
      </Row>
      <p role="status" className="text-meta">
        {updateStatus}
      </p>
      <Confirm
        open={confirmVersion !== null}
        title={
          windows
            ? `Open the Caelum ${confirmVersion} installer?`
            : `Install Caelum ${confirmVersion}?`
        }
        detail={
          windows
            ? "Finish dictation first. Caelum checks the installer against the signed release manifest, then opens it and closes the app. The installer is not Authenticode-signed, so Windows SmartScreen may prompt you. If you cancel, reopen Caelum to retry in Settings."
            : "Caelum verifies the package against the signed release manifest. Administrator authorization is required. Finish dictation first. Settings and history are preserved."
        }
        confirm={installAction}
        onCancel={() => setConfirmVersion(null)}
        onConfirm={async () => {
          try {
            const version = confirmVersion;
            if (!version) return;
            const queued = await pending.refetch();
            if (queued.isError) throw queued.error;
            if (!queued.data || queued.data.state === "installed") {
              if ((await checkUpdates()) !== version) {
                setConfirmVersion(null);
                return;
              }
              await ipc("updates.stage", { version });
            }
            const applied = await ipc("updates.apply", { version });
            setUpdate(null);
            setConfirmVersion(null);
            if (applied === "installer_launched") {
              setUpdateStatus(
                "Installer opened. Finish the update in the installer.",
              );
              await invoke("quit_app", { discard: false });
            } else if (applied === "installed") await invoke("restart_app");
            else {
              setUpdateStatus("No update is queued.");
              await pending.refetch();
            }
          } catch (error) {
            setUpdateStatus(errorText(error));
            const queued = await pending.refetch();
            if (queued.data?.state !== "queued" || queued.data.version !== confirmVersion) {
              setUpdate(null);
              setConfirmVersion(null);
            }
            throw error;
          }
        }}
      />
    </>
  );
}
