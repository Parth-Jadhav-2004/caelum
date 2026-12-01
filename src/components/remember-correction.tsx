import { useContext, useEffect, useState } from "react";
import { CorrectionSettings } from "@/lib/correction-settings";
import { errorText, ipc } from "@/lib/ipc";
import { Button } from "./ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "./ui/dialog";

type Source = { text: string } | { session: string };

export function RememberCorrection({ source }: { source: Source }) {
  const settings = useContext(CorrectionSettings);
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [heard, setHeard] = useState("");
  const [replacement, setReplacement] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [preview, setPreview] = useState<{ text: string; matches: number }>();
  const phrase = heard.trim();

  useEffect(() => {
    const phrase = heard.trim();
    if (!open || !phrase || !replacement.trim() || phrase.length > 200) return;
    let current = true;
    const timer = setTimeout(() => {
      void ipc("dictionary.preview", { text, heard: phrase, replacement })
        .then((result) => {
          if (current) setPreview(result);
        })
        .catch((reason) => {
          if (current) setError(errorText(reason));
        });
    }, 150);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [open, text, heard, replacement]);

  if (!settings) return null;
  async function begin() {
    const selection = window.getSelection()?.toString().trim();
    setError("");
    setReplacement("");
    setPreview(undefined);
    try {
      const result =
        "text" in source ? source : await ipc("transcript.latest", source);
      setText(result.text);
      setHeard(
        selection && result.text.includes(selection)
          ? selection
          : result.text.trim(),
      );
      setOpen(true);
    } catch (reason) {
      setError(errorText(reason));
    }
  }
  function edit(set: (value: string) => void, value: string) {
    setPreview(undefined);
    setError("");
    set(value);
  }
  async function save() {
    if (!settings || !preview?.matches || saving) return;
    setSaving(true);
    try {
      const { config, commit } = settings;
      await commit({
        ...config,
        cleanup: {
          ...config.cleanup,
          replacements: {
            ...config.cleanup.replacements,
            [phrase]: replacement,
          },
        },
      });
      close();
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setSaving(false);
    }
  }
  function close() {
    setOpen(false);
    setText("");
    setHeard("");
    setReplacement("");
    setPreview(undefined);
    setError("");
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (next) void begin();
        else if (!saving) close();
      }}
    >
      <DialogTrigger asChild>
        <Button variant="outline" size="sm">
          Remember this correction
        </Button>
      </DialogTrigger>
      {!open && error && <p role="alert">{error}</p>}
      <DialogContent>
        <DialogTitle>Remember this correction</DialogTitle>
        <DialogDescription>
          {settings.config.cleanup.online_replacements
            ? "Apply this spelling to future online and local dictations."
            : "Apply this spelling to future local dictations. You can enable online replacements in Dictionary."}
        </DialogDescription>
        <form
          className="grid gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <label className="grid gap-1">
            Heard phrase
            <textarea
              className="rounded-md border bg-background p-2"
              disabled={saving}
              value={heard}
              onChange={(e) => edit(setHeard, e.target.value)}
            />
          </label>
          {phrase.length > 200 && (
            <p>Shorten the heard phrase to 200 characters or fewer.</p>
          )}
          <label className="grid gap-1">
            Intended spelling
            <textarea
              className="rounded-md border bg-background p-2"
              disabled={saving}
              value={replacement}
              maxLength={1000}
              onChange={(e) => edit(setReplacement, e.target.value)}
            />
          </label>
          {preview && (
            <div aria-live="polite">
              <p className="text-meta text-muted-foreground">
                Preview · {preview.matches}{" "}
                {preview.matches === 1 ? "match" : "matches"}
              </p>
              <p className="max-h-48 overflow-auto whitespace-pre-wrap break-words">
                {preview.text}
              </p>
            </div>
          )}
          {error && <p role="alert">{error}</p>}
          <Button disabled={!preview?.matches || saving}>
            {saving ? "Saving…" : "Save correction"}
          </Button>
        </form>
      </DialogContent>
    </Dialog>
  );
}
