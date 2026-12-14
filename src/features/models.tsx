import { useId, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { ChevronDown, MoreHorizontal } from "lucide-react";
import { ipc, type SpeechModel } from "@/lib/ipc";
import { useModels } from "@/hooks/use-models";
import { useDownloads } from "@/stores/models";
import { useApp } from "@/stores/app";
import { action, Confirm, CopyButton } from "@/components/common";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

export function size(bytes: number) {
  return bytes >= 1e9
    ? `${(bytes / 1e9).toFixed(1)} GB`
    : `${Math.ceil(bytes / 1e6)} MB`;
}
function displaySize(model: SpeechModel) {
  return size(model.download_bytes);
}
const transferLabels: Partial<Record<SpeechModel["state"], string>> = {
  queued: "Queued",
  downloading: "Downloading",
  stalled: "Stalled · waiting for connection",
  paused: "Paused",
  verifying: "Verifying files",
  installing: "Installing",
};
export function modelBlocked(model: SpeechModel) {
  return (
    !!model.disabled_reason &&
    (model.state !== "installed" ||
      model.disabled_reason === "Needs an extra component.")
  );
}
export function languageName(code: string) {
  try {
    return new Intl.DisplayNames(["en"], { type: "language" }).of(code) ?? code;
  } catch {
    return code;
  }
}
export function DownloadProgress({ model }: { model: SpeechModel }) {
  const total = model.total_bytes || model.download_bytes;
  const percent = Math.min(
    100,
    Math.max(0, (model.received_bytes / Math.max(1, total)) * 100),
  );
  const checking = ["verifying", "installing"].includes(model.state);
  const detail = `${transferLabels[model.state]} · ${Math.round(percent)}% · ${size(model.received_bytes)} / ${size(total)}`;
  return (
    <div className="space-y-2">
      {checking ? (
        <div
          role="progressbar"
          aria-label={`${model.label} download`}
          aria-valuetext={detail}
          className="h-2 overflow-hidden rounded-full bg-muted"
        >
          <span className="block h-full w-1/3 bg-muted-foreground" />
        </div>
      ) : (
        <Progress
          value={percent}
          aria-label={`${model.label} download`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(percent)}
          aria-valuetext={detail}
        />
      )}
      <p className="text-meta text-muted-foreground">
        {detail}
        {!checking &&
          model.state !== "paused" &&
          model.eta_seconds !== null &&
          ` · about ${Math.max(1, Math.ceil(model.eta_seconds / 60))} min left`}
      </p>
    </div>
  );
}

function TransferControls({
  model,
  busy,
  run,
}: {
  model: SpeechModel;
  busy: boolean;
  run: (method: "models.pause" | "models.resume" | "models.cancel") => void;
}) {
  if (!["queued", "downloading", "stalled", "paused"].includes(model.state))
    return null;
  return (
    <div
      role="group"
      aria-label={`${model.label} download controls`}
      className="flex items-center gap-1"
    >
      {model.state !== "queued" && (
        <Button
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() =>
            run(model.state === "paused" ? "models.resume" : "models.pause")
          }
        >
          {model.state === "paused" ? "Resume" : "Pause"}
        </Button>
      )}
      <Button
        variant="ghost"
        size="sm"
        disabled={busy}
        onClick={() => run("models.cancel")}
      >
        Cancel
      </Button>
    </div>
  );
}

export function ModelPicker({
  selected,
  onSelect,
  applyInstalled,
  language,
  layout = "list",
}: {
  language?: string;
  layout?: "list" | "grid";
  selected?: string;
  onSelect?: (id: string) => void;
  applyInstalled?: (id: string) => Promise<void> | void;
}) {
  const { data, models, isPending, error, refetch } = useModels(language);
  const client = useQueryClient();
  const status = useApp((s) => s.status);
  const announcement = useDownloads((s) => s.announcement);
  const [all, setAll] = useState(false);
  const [draft, setDraft] = useState<string>();
  const [remove, setRemove] = useState<SpeechModel | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [damaged, setDamaged] = useState<Record<string, boolean>>({});
  const group = useId();
  const root = useRef<HTMLDivElement>(null);
  async function run(id: string, operation: () => Promise<unknown>) {
    setBusy(id);
    await action(operation);
    await refetch();
    await client.invalidateQueries({ queryKey: ["bootstrap"] });
    setBusy(null);
  }
  function select(id: string) {
    if (onSelect) onSelect(id);
    else setDraft(id);
  }
  const chosen =
    draft ?? selected ?? data?.pending_use ?? models.find((m) => m.in_use)?.id;
  if (isPending)
    return (
      <p role="status" className="py-4 text-sm text-muted-foreground">
        Checking speech models…
      </p>
    );
  if (error)
    return (
      <div role="alert" className="space-y-2">
        <p>Couldn’t check speech models.</p>
        <Button variant="outline" onClick={() => void refetch()}>
          Try again
        </Button>
      </div>
    );
  if (data?.recommended.reason_code === "unsupported")
    return (
      <p role="status" className="py-4 text-body text-muted-foreground">
        {data.recommended.reason_text}
      </p>
    );
  const collapsed = models.filter(
    (m) => m.visible || m.state !== "not_installed" || m.id === chosen,
  );
  const visible = all ? models : collapsed;
  return (
    <div className="space-y-4">
      <div aria-live="polite" aria-atomic="true" className="sr-only">
        {announcement}
      </div>
      <p className="pt-4 text-meta text-muted-foreground">
        Models use {size(data?.storage_bytes ?? 0)}
        {data?.hardware.nvidia && " · NVIDIA hardware detected"}
      </p>
      {data?.recommended.id === null && data.recommended.reason_text && (
        <p className="text-body text-muted-foreground">
          {data.recommended.reason_text}
        </p>
      )}
      <div
        ref={root}
        role="radiogroup"
        aria-label="Speech model"
        className={
          layout === "grid"
            ? "grid items-start gap-3 xl:grid-cols-2"
            : "space-y-3"
        }
      >
        {visible.map((model) => {
          const loading =
            model.runtime_state === "loading" ||
            (model.in_use && status?.engine?.state === "loading");
          const active = !!transferLabels[model.state];
          const ready = model.state === "installed";
          const disabled = modelBlocked(model);
          const id = `${group}-${model.id}`;
          return (
            <div
              key={model.id}
              className={`rounded-lg border p-4 ${chosen === model.id ? "border-foreground bg-card" : ""}`}
            >
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <input
                    type="radio"
                    name={group}
                    id={id}
                    value={model.id}
                    className="mt-1 size-4 shrink-0 accent-primary focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring"
                    checked={chosen === model.id}
                    aria-describedby={`${id}-size ${id}-state`}
                    disabled={disabled || loading || busy === model.id}
                    onChange={() => select(model.id)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        select(model.id);
                      }
                      if (
                        ![
                          "ArrowRight",
                          "ArrowDown",
                          "ArrowLeft",
                          "ArrowUp",
                        ].includes(event.key)
                      )
                        return;
                      event.preventDefault();
                      const radios = Array.from(
                        root.current?.querySelectorAll<HTMLInputElement>(
                          "input[type=radio]:not(:disabled)",
                        ) ?? [],
                      );
                      const offset = ["ArrowRight", "ArrowDown"].includes(
                        event.key,
                      )
                        ? 1
                        : -1;
                      const next =
                        radios[
                          (radios.indexOf(event.currentTarget) +
                            offset +
                            radios.length) %
                            radios.length
                        ];
                      next?.focus();
                      next?.click();
                    }}
                  />
                  <div className="min-w-0 space-y-1">
                    <label
                      htmlFor={id}
                      className="cursor-pointer text-sm font-medium"
                    >
                      {model.label}
                    </label>
                    {model.id === data?.recommended.id && (
                      <span className="ml-2 text-meta text-muted-foreground">
                        Recommended for{" "}
                        {languageName(
                          language || data?.hardware.language || "en",
                        )}
                      </span>
                    )}
                    <dl className="space-y-1 text-meta text-muted-foreground">
                      <div>
                        <dt className="inline">Wait when you stop: </dt>
                        <dd className="inline">
                          {model.decode_ms != null
                            ? `${(model.decode_ms / 1000).toFixed(1)} s last time`
                            : model.reference_wait_ms
                              ? `about ${(model.reference_wait_ms / 1000).toFixed(1)} s on a reference CPU`
                              : "Measured after your first dictation"}
                        </dd>
                      </div>
                      {(model.wer.open_asr_latest ??
                        model.wer.open_asr_v1_1) !== undefined && (
                        <div>
                          <dt className="sr-only">Accuracy</dt>
                          <dd>
                            About 1 in{" "}
                            {Math.max(
                              1,
                              Math.round(
                                100 /
                                  (model.wer.open_asr_latest ??
                                    model.wer.open_asr_v1_1 ??
                                    100),
                              ),
                            )}{" "}
                            words wrong <span>(English tests)</span>
                          </dd>
                        </div>
                      )}
                      <div>
                        <dt className="inline">Languages: </dt>
                        <dd className="inline">
                          {model.languages.includes("*")
                            ? "99 languages"
                            : model.languages.length > 3
                              ? `${model.languages.length} languages, including ${model.languages.slice(0, 3).map(languageName).join(", ")}`
                              : model.languages.map(languageName).join(", ")}
                        </dd>
                      </div>
                      <div id={`${id}-size`}>
                        <dt className="inline">Download: </dt>
                        <dd className="inline">{displaySize(model)}</dd>
                      </div>
                    </dl>
                    <p
                      id={`${id}-state`}
                      className="text-meta text-muted-foreground"
                    >
                      {transferLabels[model.state] ??
                        (ready
                          ? !onSelect && model.id === selected
                            ? "Installed · in use"
                            : "Installed"
                          : model.state === "failed"
                            ? "Download failed"
                            : "Not installed")}
                    </p>
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-1">
                  {active ? (
                    <TransferControls
                      model={model}
                      busy={busy === model.id}
                      run={(method) =>
                        void run(model.id, () => ipc(method, { id: model.id }))
                      }
                    />
                  ) : onSelect ? null : ready ? (
                    <>
                      {loading && !model.in_use ? (
                        <span
                          role="status"
                          className="px-2 text-meta text-muted-foreground"
                        >
                          Loading…
                        </span>
                      ) : model.in_use ? (
                        <span className="px-2 text-meta text-muted-foreground">
                          {loading
                            ? "Loading…"
                            : model.runtime_state === "unloaded"
                              ? "Resting · loads when needed"
                              : "Ready · in use"}
                        </span>
                      ) : (
                        <Button
                          variant="outline"
                          size="sm"
                          disabled={disabled || loading || busy === model.id}
                          onClick={() =>
                            void run(model.id, async () => {
                              if (applyInstalled)
                                await applyInstalled(model.id);
                              else await ipc("models.use", { id: model.id });
                              setDraft(model.id);
                            })
                          }
                        >
                          Use
                        </Button>
                      )}
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button
                            variant="ghost"
                            size="icon"
                            aria-label={`Actions for ${model.label}`}
                          >
                            <MoreHorizontal />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent>
                          <DropdownMenuItem
                            onSelect={() =>
                              void run(model.id, async () => {
                                const result = await ipc("models.verify", {
                                  id: model.id,
                                });
                                setDamaged((state) => ({
                                  ...state,
                                  [model.id]: !result.ok,
                                }));
                              })
                            }
                          >
                            Check files
                          </DropdownMenuItem>
                          {!model.in_use && (
                            <DropdownMenuItem onSelect={() => setRemove(model)}>
                              Remove
                            </DropdownMenuItem>
                          )}
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </>
                  ) : loading ? (
                    <span
                      role="status"
                      className="text-meta text-muted-foreground"
                    >
                      Loading…
                    </span>
                  ) : (
                    <Button
                      variant="outline"
                      size="sm"
                      aria-label={`Download ${model.label}`}
                      disabled={disabled || loading || busy === model.id}
                      onClick={() =>
                        void run(model.id, () =>
                          ipc("models.download", { id: model.id }),
                        )
                      }
                    >
                      {model.state === "failed" || damaged[model.id]
                        ? "Download again"
                        : "Download"}
                    </Button>
                  )}
                </div>
              </div>
              {active && (
                <div className="mt-4">
                  <DownloadProgress model={model} />
                </div>
              )}
              {model.runtime_message &&
                (model.runtime_state === "failed" ||
                  model.runtime_state === "error") && (
                  <p role="alert" className="mt-2 text-meta text-destructive">
                    {model.runtime_message}
                  </p>
                )}
              {model.error && (
                <p className="mt-2 text-meta text-destructive">
                  {model.error.message}
                </p>
              )}
              {damaged[model.id] && (
                <p className="mt-2 text-meta text-destructive">
                  Some files are damaged. Download them again (
                  {displaySize(model)}).
                </p>
              )}
              {disabled && (
                <p className="mt-2 text-meta text-muted-foreground">
                  {model.disabled_reason}{" "}
                  {model.disabled_reason === "Needs an extra component." && (
                    <Button
                      variant="link"
                      size="sm"
                      onClick={() =>
                        void action(() =>
                          invoke("open_model_help", {
                            whisper: model.requires_extra === "whisper",
                          }),
                        )
                      }
                    >
                      How to add it
                    </Button>
                  )}
                </p>
              )}
              <details className="mt-3 text-meta leading-6 text-muted-foreground">
                <summary className="flex w-fit cursor-pointer list-none items-center gap-1">
                  Details <ChevronDown className="size-3" />
                </summary>
                <dl className="mt-2 space-y-1">
                  <div>
                    <dt className="inline font-medium">Languages: </dt>
                    <dd className="inline">
                      {model.languages.includes("*")
                        ? "99 languages"
                        : model.languages.map(languageName).join(", ")}
                      {model.auto_language &&
                        " · Detects the language automatically"}
                    </dd>
                  </div>
                  <div>
                    <dt className="inline font-medium">Timing: </dt>
                    <dd className="inline">
                      {model.reference_wait_ms
                        ? "Reference timing uses 7–17 second English clips on an Intel i5-13450HX CPU."
                        : "This model has no reference timing yet."}{" "}
                      Your wait varies with hardware and recording length.
                    </dd>
                  </div>
                  {!!model.min_ram_available_mb && (
                    <div>
                      <dt className="inline font-medium">Memory: </dt>
                      <dd className="inline">
                        Needs at least{" "}
                        {model.min_ram_available_mb >= 1024
                          ? `${model.min_ram_available_mb / 1024} GiB`
                          : `${model.min_ram_available_mb} MiB`}{" "}
                        free to load
                      </dd>
                    </div>
                  )}
                  <div>
                    <dt className="inline font-medium">Licence: </dt>
                    <dd className="inline">
                      <a
                        href={model.licence.url}
                        target="_blank"
                        rel="noreferrer"
                        className="underline underline-offset-4"
                      >
                        {model.licence.attribution}
                      </a>
                    </dd>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    <dt className="font-medium">Stored in:</dt>
                    <dd className="break-all">{model.stored_in}</dd>
                    <CopyButton text={model.stored_in} />
                  </div>
                </dl>
              </details>
            </div>
          );
        })}
      </div>
      {collapsed.length < models.length && (
        <Button variant="ghost" size="sm" onClick={() => setAll(!all)}>
          {all
            ? "Show fewer models"
            : `Show all models (${models.length - collapsed.length})`}
        </Button>
      )}
      {data?.pending_use && (
        <p role="status" className="text-meta text-muted-foreground">
          Caelum will switch to{" "}
          {models.find((m) => m.id === data.pending_use)?.label} when it’s
          downloaded.
        </p>
      )}
      <Confirm
        open={!!remove}
        title={`Remove ${remove?.label ?? "model"}?`}
        detail={`This frees ${size(remove?.disk_bytes ?? 0)}. You can download it again anytime.`}
        confirm="Remove"
        onCancel={() => setRemove(null)}
        onConfirm={async () => {
          if (remove) await ipc("models.remove", { id: remove.id });
          setRemove(null);
          await refetch();
        }}
      />
    </div>
  );
}

export function ModelDownloadLine({
  model,
  refetch,
}: {
  model: SpeechModel;
  refetch: () => Promise<unknown>;
}) {
  const announcement = useDownloads((state) => state.announcement);
  const [busy, setBusy] = useState(false);
  if (model.state === "installed" && model.runtime_state === "loading")
    return (
      <p role="status" className="text-body text-muted-foreground">
        Loading {model.label}…
      </p>
    );
  if (
    model.state === "installed" &&
    (model.runtime_state === "failed" || model.runtime_state === "error")
  )
    return (
      <p role="alert" className="text-body text-destructive">
        {model.runtime_message || "Couldn't load the model. Retry in Settings."}
      </p>
    );
  if (model.state === "installed")
    return (
      <p role="status" className="text-sm text-muted-foreground">
        {model.label}
        {model.runtime_state === "ready" ? " is ready" : " downloaded"}
      </p>
    );
  if (!transferLabels[model.state] && model.state !== "failed") return null;
  return (
    <section
      aria-label="Speech model download"
      className="space-y-3 rounded-lg border p-4"
    >
      <div className="sr-only" aria-live="polite" aria-atomic="true">
        {announcement}
      </div>
      <div className="flex items-center justify-between gap-2">
        <p className="text-sm">{model.label}</p>
        <TransferControls
          model={model}
          busy={busy}
          run={async (method) => {
            setBusy(true);
            await action(() => ipc(method, { id: model.id }));
            await refetch();
            setBusy(false);
          }}
        />
      </div>
      {model.state === "failed" ? (
        <p role="alert" className="text-meta text-destructive">
          {model.error?.message ?? "Download failed. Retry in Settings."}
        </p>
      ) : (
        <DownloadProgress model={model} />
      )}
    </section>
  );
}
