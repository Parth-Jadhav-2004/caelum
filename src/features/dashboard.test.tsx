import { CorrectionSettings } from "@/lib/correction-settings";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { vi, describe, it, expect, beforeEach } from "vitest";
import { Dashboard, DeviceSelect } from "./dashboard";
import { History } from "./history";
import { Shortcut } from "./settings";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useApp } from "@/stores/app";
import { ipc, type Config } from "@/lib/ipc";
import { testConfig } from "@/test-config";
import { noModels } from "@/test-models";
vi.mock("@/lib/ipc", () => ({ ipc: vi.fn(), errorText: String }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn() }));
const config = {
  ...testConfig,
  app: {
    hotkey: "SUPER + ALT + V",
    microphone: "missing",
    recording_mode: "hold",
  },
  desktop: { history_enabled: true },
} as Config;
function mount(ui: React.ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <TooltipProvider>{ui}</TooltipProvider>
    </QueryClientProvider>,
  );
}
beforeEach(() => {
  vi.clearAllMocks();
  useApp.setState({
    status: {
      running: true,
      state: "hidden",
      title: "Ready",
      detail: "Hold your shortcut.",
      paused: false,
    },
    page: "home",
  });
  vi.mocked(ipc).mockImplementation((async (method: string) => {
    if (method === "transcript.latest") return { text: "- First\n- Second" };
    if (method === "models.list") return noModels;
    if (method === "devices") return [];
    if (method === "history") return [];
    if (method === "summary") return { daily: {}, activity: {} };
    return { ok: true };
  }) as typeof ipc);
});
describe("recording controls", () => {
  it("flags an inactive portal shortcut alongside the usable Record button", () => {
    useApp.setState({
      status: {
        ...useApp.getState().status!,
        backend: "portable",
        shortcut_mode: "manual",
        shortcut_description: "Shortcut inactive. Use Record / Finish recording.",
      },
    });
    mount(<Dashboard config={config} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Shortcut inactive. Use Record / Finish recording.");
    expect(screen.getByRole("button", { name: "Record" })).toBeEnabled();
  });
  it("starts and finishes recording through the typed boundary", async () => {
    const user = userEvent.setup();
    mount(<Dashboard config={config} />);
    await user.click(screen.getByRole("button", { name: "Record" }));
    expect(ipc).toHaveBeenCalledWith("control", { action: "start" });
    useApp.setState({
      status: {
        running: true,
        state: "recording",
        title: "Recording",
        detail: "Release to stop.",
        paused: false,
      },
    });
    await user.click(
      await screen.findByRole("button", { name: "Finish recording" }),
    );
    expect(ipc).toHaveBeenCalledWith("control", { action: "stop" });
  });
  it("keeps retry audio protected from a new recording", async () => {
    useApp.setState({
      status: {
        running: true,
        state: "error",
        title: "Awaiting retry",
        detail: "Audio in memory.",
        paused: false,
        pending_audio: true,
      },
    });
    mount(<Dashboard config={config} />);
    expect(screen.getByRole("button", { name: "Record" })).toBeDisabled();
    await userEvent.click(
      screen.getByRole("button", { name: "Retry dictation" }),
    );
    expect(ipc).toHaveBeenCalledWith("control", { action: "retry" });
    expect(
      screen.getByRole("button", { name: "Discard recording" }),
    ).toBeEnabled();
  });
  it("offers the undelivered transcript on request without a Copy action", async () => {
    useApp.setState({
      status: {
        running: true, state: "ready_to_copy", title: "Text wasn’t inserted",
        detail: "The original input couldn’t accept the text.", paused: false,
        can_copy: true, finished_session: "s1",
      },
    });
    mount(<Dashboard config={config} />);
    expect(screen.queryByRole("button", { name: "Copy transcript" })).not.toBeInTheDocument();
    expect(ipc).not.toHaveBeenCalledWith("transcript.latest", { session: "s1" });
    await userEvent.click(screen.getByText("View transcript"));
    expect(await screen.findByText("- First - Second")).toHaveTextContent("- First - Second");
  });
  it("shows a steady recording status on Home", () => {
    useApp.setState({ status: { running: true, state: "recording", title: "Recording", detail: "", paused: false } });
    mount(<Dashboard config={config} />);
    expect(screen.getByText("Recording…")).toBeVisible();
    expect(screen.queryByRole("img", { name: "Microphone input level" })).toBeNull();
  });
  it("shows the last Windows notice when Home opens after retry expired", () => {
    const notice = "Retry window expired. Pending audio discarded; record again.";
    useApp.setState({
      status: {
        running: true, backend: "windows", state: "hidden", paused: false,
        title: "Ready", detail: "Hold your shortcut.", notice,
      },
    });
    mount(<Dashboard config={config} />);
    expect(screen.getByText(notice).closest('[role="status"]')).toBeVisible();
    expect(screen.queryByRole("button", { name: "Retry dictation" })).not.toBeInTheDocument();
  });
  it("only marks a configured microphone missing after discovery finishes", async () => {
    mount(<DeviceSelect value="missing" onChange={vi.fn()} />);
    const trigger = screen.getByRole("combobox", { name: "Microphone" });
    expect(trigger).not.toHaveTextContent("not detected");
    await screen.findByText("missing (configured, not detected)", { selector: "[data-slot=select-value]" });
    expect(trigger).toHaveTextContent("configured, not detected");
  });
});
it("captures modified shortcuts and permits Escape cancellation", async () => {
  const change = vi.fn();
  mount(<Shortcut value="SUPER + V" change={change} />);
  const button = screen.getByRole("button", { name: "Recording shortcut" });
  await userEvent.click(button);
  await userEvent.keyboard("{Control>}k{/Control}");
  expect(change).toHaveBeenCalledWith("CTRL + K");
  await userEvent.click(button);
  await userEvent.keyboard("{Escape}");
  expect(button).toHaveTextContent("SUPER + V");
});
it("labels the Windows modifier Win in the shortcut control", () => {
  const userAgent = vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Windows NT");
  try {
    mount(<Shortcut value="CTRL + SUPER" change={vi.fn()} />);
    expect(screen.getByRole("button", { name: "Recording shortcut" })).toHaveTextContent("Ctrl + Win");
  } finally {
    userAgent.mockRestore();
  }
});
it("requires confirmation before deleting transcripts", async () => {
  vi.mocked(ipc).mockImplementation(async (method) =>
    method === "history"
      ? [
          {
            id: "1",
            created_at: "2026-11-13",
            final_transcript: "Private words",
            duration_ms: 1000,
            word_count: 2,
            refined: 1,
            copied: 0,
          },
        ]
      : ({ ok: true } as never),
  );
  mount(<History />);
  await userEvent.click(
    await screen.findByRole("button", { name: "Delete dictation" }),
  );
  expect(ipc).not.toHaveBeenCalledWith("history.delete", expect.anything());
  expect(screen.getByRole("alertdialog")).toHaveTextContent(
    "Clipboard copies, exports, and lifetime word totals remain",
  );
  await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
});
it("keeps native capture on the global shortcut so text targets the original app", () => {
  useApp.setState({
    status: {
      running: true,
      backend: "hyprland",
      state: "hidden",
      title: "Ready",
      detail: "Hold your shortcut.",
      paused: false,
    },
  });
  mount(<Dashboard config={config} />);
  expect(
    screen.queryByRole("button", { name: "Record" }),
  ).not.toBeInTheDocument();
  expect(
    screen.getByRole("heading", { name: /Hold .* to dictate/ }),
  ).toHaveTextContent(config.app.hotkey);
});

it("limits Home to three recent dictations and links to the complete history", async () => {
  vi.mocked(ipc).mockImplementation((async (method: string) =>
    method === "history"
      ? Array.from({ length: 5 }, (_, i) => ({
          id: String(i),
          created_at: new Date().toISOString(),
          final_transcript: `Dictation ${i}`,
          word_count: 2,
          duration_ms: 1000,
          refined: 1,
          copied: 0,
        }))
      : method === "summary"
        ? { daily: {}, activity: {} }
        : { ok: true }) as typeof ipc);
  mount(<Dashboard config={config} />);
  await screen.findByText("Dictation 0");
  expect(
    screen
      .getAllByRole("paragraph")
      .filter((p) => p.textContent?.startsWith("Dictation")),
  ).toHaveLength(3);
  expect(screen.queryByText("Dictation 3")).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "See all" }));
  expect(useApp.getState().page).toBe("history");
});
it("shows full history metadata in a separate detail panel", async () => {
  vi.mocked(ipc).mockImplementation((async (method: string) =>
    method === "history"
      ? [
          {
            id: "detail",
            created_at: new Date().toISOString(),
            final_transcript: "Selectable history text",
            word_count: 3,
            duration_ms: 1200,
            refined: 1,
            copied: 0,
          },
        ]
      : { ok: true }) as typeof ipc);
  mount(<History />);
  await userEvent.click(
    await screen.findByRole("button", { name: "Show dictation details" }),
  );
  expect(
    screen.getByRole("complementary", { name: "Dictation details" }),
  ).toHaveTextContent("3 words");
  expect(
    screen.getByRole("complementary", { name: "Dictation details" }),
  ).toHaveFocus();
  await userEvent.click(
    screen.getByRole("button", { name: "Close dictation details" }),
  );
  expect(
    screen.queryByRole("complementary", { name: "Dictation details" }),
  ).not.toBeInTheDocument();
  expect(
    screen.getByRole("button", { name: "Show dictation details" }),
  ).toHaveFocus();
});

it("keeps the previous history visible while a new search is loading", async () => {
  const entry = {
    id: "search",
    created_at: new Date().toISOString(),
    final_transcript: "Existing words",
    word_count: 2,
    duration_ms: 1000,
    refined: 1,
    copied: 0,
  };
  let completeSearch: (value: (typeof entry)[]) => void = () => {};
  vi.mocked(ipc).mockImplementation(((method, params) => {
    if (method === "history") {
      return (params as { query?: string }).query
        ? new Promise((resolve) => {
            completeSearch = resolve;
          })
        : Promise.resolve([entry]);
    }
    return Promise.resolve({ ok: true });
  }) as typeof ipc);
  mount(<History />);
  await screen.findByText("Existing words");
  await userEvent.type(
    screen.getByRole("textbox", { name: "Search your dictations" }),
    "found",
  );
  expect(screen.getByText("Existing words")).toBeVisible();
  expect(screen.queryByLabelText("Loading dictations")).not.toBeInTheDocument();
  completeSearch([{ ...entry, final_transcript: "Found words" }]);
  expect(await screen.findByText("Found words")).toBeVisible();
});

it.each(["home", "history"])("previews and confirms a correction from %s", async (page) => {
  const user = userEvent.setup();
  const commit = vi.fn().mockResolvedValue(undefined);
  const entry = {
    id: "1", created_at: "2026-11-30", final_transcript: "Ask sea lum.",
    duration_ms: 900, word_count: 3, copied: 0, refined: 0,
  };
  const settings = {
    ...testConfig,
    desktop: { ...testConfig.desktop, history_enabled: false },
    cleanup: { ...testConfig.cleanup, replacements: { "test id": "test_ID" } },
  };
  vi.mocked(ipc).mockImplementation((async (method: string) => {
    if (method === "bootstrap") return { config: settings };
    if (method === "history") return page === "history" ? [entry] : [];
    if (method === "transcript.latest") return { text: entry.final_transcript };
    if (method === "dictionary.preview") return { text: "Ask Caelum.", matches: 1 };
    return {};
  }) as typeof ipc);
  useApp.setState({ status: { ...useApp.getState().status!, finished_session: "s1" } });
  mount(
    <CorrectionSettings.Provider value={{ config: settings, commit }}>
      {page === "home" ? <Dashboard config={settings} /> : <History />}
    </CorrectionSettings.Provider>,
  );
  if (page === "history")
    await user.click(await screen.findByRole("button", { name: "Show dictation details" }));
  expect(ipc).not.toHaveBeenCalledWith("transcript.latest", expect.anything());
  await user.click(await screen.findByRole("button", { name: "Remember this correction" }));
  if (page === "home") expect(ipc).toHaveBeenCalledWith("transcript.latest", { session: "s1" });
  const heard = await screen.findByRole("textbox", { name: "Heard phrase" });
  expect(heard).toHaveValue(entry.final_transcript);
  await user.clear(heard);
  await user.type(heard, "sea lum");
  expect(screen.getByRole("button", { name: "Save correction" })).toBeDisabled();
  await user.type(screen.getByRole("textbox", { name: "Intended spelling" }), "Caelum");
  expect(await screen.findByText("Ask Caelum.")).toBeVisible();
  expect(ipc).toHaveBeenCalledWith("dictionary.preview", {
    text: entry.final_transcript, heard: "sea lum", replacement: "Caelum",
  });
  expect(commit).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "Save correction" }));
  expect(commit).toHaveBeenCalledWith({ ...settings, cleanup: {
    ...settings.cleanup, replacements: { "test id": "test_ID", "sea lum": "Caelum" },
  } });
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});
