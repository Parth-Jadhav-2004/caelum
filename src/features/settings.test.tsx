import { invoke } from "@tauri-apps/api/core";
import { act, render, screen, within, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, it, expect, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { Dictionary, Settings } from "./settings";
import { ipc } from "@/lib/ipc";
import { testModels } from "@/test-models";
import { testConfig } from "@/test-config";
import { useApp } from "@/stores/app";
import { useDownloads } from "@/stores/models";
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => undefined),
}));
vi.mock("@/lib/ipc", () => ({ ipc: vi.fn(), errorText: String }));

beforeEach(() => useApp.setState({ settingsGroup: "General", updateNotice: null }));

function mount(storage: string | { description: string; storage: string }) {
  vi.mocked(ipc).mockImplementation((async (method: string) => {
    if (method === "bootstrap")
      return { credentials: { GROQ_API_KEY: storage } };
    if (method === "devices") return [];
    return false;
  }) as typeof ipc);
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <Settings config={testConfig} change={vi.fn()} saveState="Saved" />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}
describe("credential storage warning", () => {
  it("warns for unencrypted files and links to key management", async () => {
    mount({ description: "Saved locally", storage: "file" });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "API keys are stored unencrypted",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Transcription" }),
    );
    await userEvent.click(screen.getByRole("button", { name: "Manage keys" }));
    expect(useApp.getState().page).toBe("setup");
  });
  it("supports legacy unencrypted descriptions", async () => {
    mount("key saved in private file (not encrypted)");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "API keys are stored unencrypted",
    );
  });
  it.each([
    { description: "not encrypted is only display text", storage: "keyring" },
    "key saved in desktop keyring",
    "key present in environment",
    "key missing; open setup to add a key",
  ])("does not warn for %s", async (storage) => {
    mount(storage);
    await screen.findByRole("combobox", { name: "Microphone" });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });
});

it("keeps model browsing passive and restores the confirmed transfer when returning to Transcription", async () => {
  useApp.setState({ settingsGroup: "Transcription" });
  const list = structuredClone(testModels);
  const model = list.models[1];
  model.visible = false;
  model.total_bytes = model.download_bytes;
  const client = new QueryClient();
  const config = structuredClone(testConfig);
  config.stt.engine = "local";
  const commit = vi.fn();
  vi.mocked(ipc)
    .mockClear()
    .mockImplementation((async (method: string, params: { id?: string }) => {
      if (method === "bootstrap") return { config, credentials: {} };
      if (method === "models.list") return structuredClone(list);
      if (method === "models.download" && params.id === model.id)
        model.state = "queued";
      return { ok: true };
    }) as typeof ipc);
  render(
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <Settings
          config={config}
          change={vi.fn()}
          commit={commit}
          saveState="Saved"
        />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: "Show all models (1)" }),
  );
  await userEvent.click(screen.getByRole("radio", { name: "Parakeet" }));
  await userEvent.keyboard("{ArrowDown}{ArrowDown}{ArrowUp} ");
  const radio = screen.getByRole("radio", { name: model.label });
  expect(radio).toBeChecked();
  expect(radio).toHaveAccessibleDescription("Download: 109 MB Not installed");
  expect(commit).not.toHaveBeenCalled();
  expect(
    vi
      .mocked(ipc)
      .mock.calls.filter(
        ([method]) => method.startsWith("models.") && method !== "models.list",
      ),
  ).toEqual([]);
  await userEvent.click(
    screen.getByRole("button", { name: `Download ${model.label}` }),
  );
  const bar = { name: `${model.label} download` };
  expect(await screen.findByRole("progressbar", bar)).toHaveAttribute(
    "aria-valuenow",
    "0",
  );
  await userEvent.click(screen.getByRole("button", { name: "Appearance" }));
  function progress(
    state: "downloading" | "verifying" | "ready",
    bytes: number,
  ) {
    useDownloads
      .getState()
      .update({
        id: model.id,
        state,
        received_bytes: bytes,
        total_bytes: model.total_bytes,
        error: null,
        eta_seconds: null,
        bytes_per_sec: 0,
      });
  }
  act(() => progress("downloading", 54_000_000));
  await userEvent.click(screen.getByRole("button", { name: "Transcription" }));
  expect(await screen.findByRole("progressbar", bar)).toHaveAttribute(
    "aria-valuetext",
    "Downloading · 50% · 54 MB / 109 MB",
  );
  act(() => progress("verifying", model.total_bytes));
  expect(screen.getByRole("progressbar", bar)).toHaveAttribute(
    "aria-valuetext",
    expect.stringContaining("Verifying files"),
  );
  expect(screen.queryByRole("button", { name: "Use" })).toBeNull();
  model.state = "installed";
  await act(async () => {
    progress("ready", model.total_bytes);
    await client.invalidateQueries({ queryKey: ["models"] });
  });
  await userEvent.click(await screen.findByRole("button", { name: "Use" }));
  expect(commit).toHaveBeenCalledWith({
    ...config,
    stt: { ...config.stt, local_model: model.id },
  });
  expect(
    vi
      .mocked(ipc)
      .mock.calls.filter(
        ([method]) => method === "models.download" || method === "models.use",
      ),
  ).toEqual([["models.download", { id: model.id }]]);
});

it("offers exactly seven settings groups and keeps advanced fields separate", async () => {
  mount({ description: "Saved", storage: "keyring" });
  const nav = screen.getByRole("navigation", { name: "Settings groups" });
  expect(nav.querySelectorAll("button")).toHaveLength(7);
  expect(screen.queryByLabelText("Provider URL")).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "Advanced" }));
  expect(screen.getAllByLabelText("Provider URL")).toHaveLength(2);
});
it("adds and removes vocabulary through the existing settings contract", async () => {
  useApp.setState({ settingsGroup: "Dictionary" });
  const change = vi.fn();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <Settings
          config={{
            ...testConfig,
            stt: { ...testConfig.stt, vocabulary: "Caelum" },
          }}
          change={change}
          saveState="Saved"
        />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  await userEvent.type(
    screen.getByRole("textbox", { name: "New word" }),
    "Parth",
  );
  await userEvent.click(screen.getByRole("button", { name: "Add" }));
  expect(change).toHaveBeenLastCalledWith(
    expect.objectContaining({
      stt: expect.objectContaining({ vocabulary: "Caelum, Parth" }),
    }),
  );
  await userEvent.click(screen.getByRole("button", { name: "Remove Caelum" }));
  expect(change).toHaveBeenLastCalledWith(
    expect.objectContaining({
      stt: expect.objectContaining({ vocabulary: "" }),
    }),
  );
});
it("saves Forever without changing the existing day limit", async () => {
  useApp.setState({ settingsGroup: "Privacy & data" });
  const change = vi.fn();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <Settings
          config={testConfig}
          change={change}
          saveState="Saved"
        />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  expect(
    screen.queryByRole("switch", { name: /copy transcripts to clipboard/i }),
  ).not.toBeInTheDocument();
  await userEvent.click(
    screen.getByRole("combobox", { name: "Keep history for" }),
  );
  await userEvent.click(screen.getByRole("option", { name: "Forever" }));
  expect(change).toHaveBeenLastCalledWith(
    expect.objectContaining({
      desktop: expect.objectContaining({
        history_forever: true,
        retention_days: 30,
      }),
    }),
  );
});

it("resets connection feedback when the checked provider changes", async () => {
  useApp.setState({ settingsGroup: "Transcription" });
  vi.mocked(ipc).mockImplementation((async (method: string) =>
    method === "bootstrap"
      ? { credentials: {} }
      : method === "providers.check"
        ? "Connected"
        : false) as typeof ipc);
  const client = new QueryClient();
  const view = (config: typeof testConfig) => (
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <Settings
          config={config}
          change={vi.fn()}
          saveState="Saved"
        />
      </TooltipProvider>
    </QueryClientProvider>
  );
  const mounted = render(view(testConfig));
  await userEvent.click(
    screen.getByRole("button", { name: "Test connection" }),
  );
  await screen.findByText("Connected");
  mounted.rerender(
    view({ ...testConfig, stt: { ...testConfig.stt, model: "another-model" } }),
  );
  expect(screen.queryByText("Connected")).not.toBeInTheDocument();
});

it.each([
  "Transcription: key missing; open Manage keys",
  "Transcription: model unavailable; choose another model in Advanced",
  "Transcription: connected (model available)\nRefinement: invalid API key",
])(
  "shows the provider check result without claiming success: %s",
  async (result) => {
    mount({ description: "Saved", storage: "keyring" });
    const original = vi.mocked(ipc).getMockImplementation()!;
    vi.mocked(ipc).mockImplementation(((method, params) =>
      method === "providers.check"
        ? Promise.resolve(result)
        : original(method, params)) as typeof ipc);
    await userEvent.click(
      screen.getByRole("button", { name: "Transcription" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Test connection" }),
    );
    expect(
      await screen.findByText(result.replace(/\n/g, " ")),
    ).toBeInTheDocument();
    expect(screen.queryByText("Connected ✓")).not.toBeInTheDocument();
  },
);

it("keeps update checks independent of an in-flight connection check", async () => {
  useApp.setState({ settingsGroup: "Transcription" });
  vi.mocked(ipc).mockImplementation((async (method: string) =>
    method === "bootstrap"
      ? { credentials: {} }
      : method === "providers.check"
        ? new Promise(() => {})
        : method === "updates.check"
          ? null
          : false) as typeof ipc);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <Settings
          config={testConfig}
          change={vi.fn()}
          saveState="Saved"
        />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  await userEvent.click(
    screen.getByRole("button", { name: "Test connection" }),
  );
  expect(screen.getByRole("button", { name: "Checking…" })).toBeDisabled();
  await userEvent.click(screen.getByRole("button", { name: "System" }));
  expect(
    await screen.findByRole("button", { name: "Check updates" }),
  ).toBeEnabled();
});

it("shows help on screen and focuses the selected group without repeated headings", async () => {
  mount({ description: "Saved", storage: "keyring" });
  await userEvent.click(screen.getByRole("button", { name: "System" }));
  expect(
    await screen.findByText("Caelum verifies updates against a signed release manifest."),
  ).toBeVisible();
  expect(screen.getByRole("region", { name: "System" })).toHaveFocus();
  expect(
    screen.queryByRole("heading", { name: "System" }),
  ).not.toBeInTheDocument();
});

it("offers a signed Nightly release for confirmation inside Settings", async () => {
  useApp.setState({ settingsGroup: "System" });
  const change = vi.fn();
  vi.mocked(ipc).mockImplementation((async (method: string) =>
    method === "updates.check" ? { version: "0.6.0-rc.10" } : null) as typeof ipc);
  const client = new QueryClient();
  const view = (channel: string) => (
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <Settings config={{ ...testConfig, desktop: { ...testConfig.desktop, update_channel: channel } }}
          change={change} saveState="Saved" />
      </TooltipProvider>
    </QueryClientProvider>
  );
  const app = render(view("stable"));
  await userEvent.click(await screen.findByRole("combobox", { name: "Update channel" }));
  await userEvent.click(screen.getByRole("option", { name: "Nightly" }));
  expect(change).toHaveBeenCalledWith({ ...testConfig, desktop: { ...testConfig.desktop, update_channel: "nightly" } });
  app.rerender(view("nightly"));
  await userEvent.click(await screen.findByRole("button", { name: "Check updates" }));
  await userEvent.click(await screen.findByRole("button", { name: "Update & restart" }));
  expect(screen.getByRole("alertdialog")).toHaveTextContent("Install Caelum 0.6.0-rc.10?");
  expect(vi.mocked(ipc).mock.calls.some(([method]) => method === "updates.stage")).toBe(false);
  app.rerender(view("stable"));
  expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  expect(await screen.findByRole("button", { name: "Check updates" })).toBeVisible();
});

it.each(["installed", "no_update"])(
  "restarts only when an update was installed (%s)",
  async (applied) => {
    vi.mocked(invoke).mockClear();
    mount({ description: "Saved", storage: "keyring" });
    let queued = true;
    const original = vi.mocked(ipc).getMockImplementation()!;
    vi.mocked(ipc).mockImplementation(((method, params) => {
      if (method === "updates.pending") return Promise.resolve(queued ? { state: "queued", version: "0.4.3" } : null);
      if (method === "updates.apply") {
        queued = false;
        return Promise.resolve(applied);
      }
      return original(method, params);
    }) as typeof ipc);
    await userEvent.click(screen.getByRole("button", { name: "System" }));
    await userEvent.click(
      await screen.findByRole("button", { name: "Update & restart" }),
    );
    await userEvent.click(
      within(screen.getByRole("alertdialog")).getByRole("button", {
        name: "Update & restart",
      }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument(),
    );
    if (applied === "installed") expect(invoke).toHaveBeenCalledWith("restart_app");
    else {
      expect(invoke).not.toHaveBeenCalledWith("restart_app");
      expect(screen.getByRole("status")).toHaveTextContent(
        "No update is queued",
      );
    }
  },
);

it("explains SmartScreen before handing off to the Windows installer and quitting", async () => {
  const agent = vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Windows NT");
  try {
    vi.mocked(invoke).mockClear();
    mount({ description: "Saved", storage: "keyring" });
    const original = vi.mocked(ipc).getMockImplementation()!;
    vi.mocked(ipc).mockImplementation(((method, params) =>
      method === "updates.pending" ? Promise.resolve({ state: "queued", version: "0.4.3" })
      : method === "updates.apply" ? Promise.resolve("installer_launched")
      : original(method, params)) as typeof ipc);
    await userEvent.click(screen.getByRole("button", { name: "System" }));
    await userEvent.click(await screen.findByRole("button", { name: "Open installer" }));
    const dialog = screen.getByRole("alertdialog");
    expect(dialog).toHaveTextContent("signed release manifest");
    expect(dialog).toHaveTextContent("not Authenticode-signed");
    expect(dialog).toHaveTextContent("SmartScreen");
    await userEvent.click(within(dialog).getByRole("button", { name: "Open installer" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("quit_app", { discard: false }));
    expect(invoke).not.toHaveBeenCalledWith("restart_app");
    expect(ipc).not.toHaveBeenCalledWith("updates.stage", {});
  } finally {
    agent.mockRestore();
  }
});

it("retains a queued update after failure and shows its installation error", async () => {
  mount({ description: "Saved", storage: "keyring" });
  let queued = false;
  const original = vi.mocked(ipc).getMockImplementation()!;
  vi.mocked(ipc).mockImplementation(((method, params) => {
    if (method === "updates.pending") return Promise.resolve(queued ? { state: "queued", version: "0.4.3" } : null);
    if (method === "updates.check")
      return Promise.resolve({ version: "0.4.3" });
    if (method === "updates.stage") {
      queued = true;
      return Promise.resolve("0.4.3");
    }
    if (method === "updates.apply")
      return Promise.reject("The package database is locked.");
    return original(method, params);
  }) as typeof ipc);
  await userEvent.click(screen.getByRole("button", { name: "System" }));
  await userEvent.click(
    await screen.findByRole("button", { name: "Check updates" }),
  );
  await userEvent.click(
    await screen.findByRole("button", { name: "Update & restart" }),
  );
  const confirm = within(screen.getByRole("alertdialog")).getByRole("button", {
    name: "Update & restart",
  });
  await userEvent.click(confirm);
  expect(
    await screen.findByText("The package database is locked."),
  ).toBeVisible();
  await waitFor(() => expect(confirm).toBeEnabled());
  await userEvent.click(confirm);
  expect(
    vi.mocked(ipc).mock.calls.filter(([method]) => method === "updates.stage"),
  ).toHaveLength(1);
});


it("preserves cloud preferences while editing offline transcription settings", async () => {
  useApp.setState({ settingsGroup: "Transcription" });
  const change = vi.fn();
  vi.mocked(ipc).mockImplementation((async (method: string) => method === "models.list" ? testModels : {}) as typeof ipc);
  const config = {
    ...testConfig,
    stt: { ...testConfig.stt, engine: "local", local_model: "parakeet-110m" },
    cleanup: { ...testConfig.cleanup, model: "cloud-cleanup" },
  };
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <Settings config={config} change={change} saveState="Saved" />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  expect(screen.queryByRole("combobox", { name: "Text cleanup" })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole("combobox", { name: "Transcription engine" }));
  await userEvent.click(screen.getByRole("option", { name: "Online" }));
  expect(change).toHaveBeenLastCalledWith(expect.objectContaining({
    stt: expect.objectContaining({ engine: "online", local_model: "parakeet-110m" }),
    cleanup: config.cleanup,
  }));
});

it("opens the cleanup provider settings from online transcription", async () => {
  useApp.setState({ settingsGroup: "Transcription" });
  const change = vi.fn();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <Settings config={testConfig} change={change} saveState="Saved" />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  await userEvent.click(screen.getByRole("button", { name: "Provider settings" }));
  expect(screen.getByRole("heading", { name: "Online text cleanup" })).toBeVisible();
  expect(change).not.toHaveBeenCalled();
});

it("asks again if a different release is available at confirmation", async () => {
  mount({ description: "Saved", storage: "keyring" });
  let version = "0.6.0-rc.10";
  const original = vi.mocked(ipc).getMockImplementation()!;
  vi.mocked(ipc).mockImplementation(((method, params) =>
    method === "updates.check" ? Promise.resolve({ version })
      : method === "updates.pending" ? Promise.resolve(null)
      : original(method, params)) as typeof ipc);
  await userEvent.click(screen.getByRole("button", { name: "System" }));
  await userEvent.click(await screen.findByRole("button", { name: "Check updates" }));
  await userEvent.click(await screen.findByRole("button", { name: "Update & restart" }));
  version = "0.6.0";
  await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Update & restart" }));
  await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
  expect(screen.getByRole("status")).toHaveTextContent("Version 0.6.0 is available.");
  expect(ipc).not.toHaveBeenCalledWith("updates.stage", { version: "0.6.0" });
});

it.each([
  ["distil-large-v3.5", "Whisper initial prompt"],
  ["parakeet-110m", "unsupported characters"],
  ["canary-180m", "without vocabulary hints"],
  ["cohere-transcribe", "without vocabulary hints"],
  ["cohere-transcribe-2.0", "without vocabulary hints"],
  ["cohere-transcribe-2.0-nano", "without vocabulary hints"],
  ["moonshine-base", "without vocabulary hints"],
])("shows the hint support for %s and its configured fallback", (model, hint) => {
  render(<Dictionary config={{ ...testConfig, stt: {
    ...testConfig.stt, engine: "local", local_model: model, fallback: "online",
  } }} change={vi.fn()} />);
  expect(screen.getByText(new RegExp(hint))).toBeVisible();
  expect(screen.getByText(/Fallback · Online speech sends your vocabulary/)).toBeVisible();
});

it("explains and explicitly enables the expanded scope of existing rules", async () => {
  const change = vi.fn();
  const config = { ...testConfig, cleanup: { ...testConfig.cleanup,
    online_replacements: false, replacements: { "sea lum": "Caelum" },
  } };
  render(<Dictionary config={config} change={change} />);
  const scope = screen.getByRole("switch", { name: "Use replacements for online dictation" });
  expect(scope).not.toBeChecked();
  expect(screen.getByText(/also applies every saved rule/)).toBeVisible();
  await userEvent.click(scope);
  expect(change).toHaveBeenCalledWith({ ...config, cleanup: { ...config.cleanup, online_replacements: true } });
});
