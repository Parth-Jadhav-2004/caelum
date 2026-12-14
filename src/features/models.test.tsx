import { act, render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, expect, it, vi } from "vitest";
import { ModelPicker } from "./models";
import { ipc, type ModelList, type SpeechModel } from "@/lib/ipc";
import { testModels } from "@/test-models";
import { useDownloads } from "@/stores/models";
import { useApp } from "@/stores/app";
import { TooltipProvider } from "@/components/ui/tooltip";
vi.mock("@/lib/ipc", () => ({ ipc: vi.fn(), errorText: String }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
let data: ModelList;
beforeEach(() => {
  data = structuredClone(testModels);
  data.models = [data.models[0]];
  useDownloads.setState({ progress: {}, announcement: "" });
  useApp.setState({ status: null });
  vi.clearAllMocks();
  vi.mocked(ipc).mockImplementation((async (method: string) =>
    method === "models.list" ? data : { ok: true }) as typeof ipc);
});
function mount(
  onSelect?: (id: string) => void,
  applyInstalled?: (id: string) => void,
) {
  return render(
    <QueryClientProvider
      client={
        new QueryClient({ defaultOptions: { queries: { retry: false } } })
      }
    >
      <TooltipProvider>
        <ModelPicker
          onSelect={onSelect}
          applyInstalled={applyInstalled}
          selected={onSelect ? "parakeet-v3" : undefined}
        />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}
it.each<[SpeechModel["state"], string]>([
  ["not_installed", "Download"],
  ["queued", "Queued"],
  ["downloading", "Pause"],
  ["paused", "Resume"],
  ["verifying", "Verifying files"],
  ["installing", "Installing"],
  ["installed", "Use"],
  ["failed", "Download again"],
])("renders %s calmly", async (state, label) => {
  data.models[0].state = state;
  mount();
  expect(
    (await screen.findAllByText(label, { exact: true })).length,
  ).toBeGreaterThan(0);
});
it("downloads a fallback without changing engines, then offers it for selection", async () => {
  const select = vi.fn();
  vi.mocked(ipc).mockImplementation((async (method: string) => {
    if (method === "models.list") return structuredClone(data);
    if (method === "models.download") data.models[0].state = "installed";
    return { ok: true };
  }) as typeof ipc);
  mount(undefined, select);
  await userEvent.click(await screen.findByRole("radio"));
  expect(select).not.toHaveBeenCalled();
  expect(ipc).not.toHaveBeenCalledWith("models.download", expect.anything());
  await userEvent.click(
    screen.getByRole("button", { name: "Download Parakeet" }),
  );
  expect(select).not.toHaveBeenCalled();
  expect(ipc).not.toHaveBeenCalledWith("models.use", expect.anything());
  await userEvent.click(await screen.findByRole("button", { name: "Use" }));
  expect(select).toHaveBeenCalledWith("parakeet-v3");
});
it("shows in-use and loading states without offering removal", async () => {
  data.models[0].state = "installed";
  data.models[0].in_use = true;
  useApp.setState({
    status: {
      running: true,
      paused: false,
      title: "",
      detail: "",
      state: "hidden",
      engine: {
        kind: "local",
        model: "parakeet-v3",
        state: "loading",
        message: "",
      },
    },
  });
  mount();
  expect(await screen.findByText("Loading…")).toBeInTheDocument();
  await userEvent.click(
    screen.getByRole("button", { name: "Actions for Parakeet" }),
  );
  expect(
    screen.getByRole("menuitem", { name: "Check files" }),
  ).toBeInTheDocument();
  expect(
    screen.queryByRole("menuitem", { name: "Remove" }),
  ).not.toBeInTheDocument();
});
it("has accessible progress and state-only live announcements", async () => {
  Object.assign(data.models[0], {
    state: "downloading",
    received_bytes: 212000000,
    total_bytes: 671000000,
  });
  mount();
  const progress = await screen.findByRole("progressbar");
  expect(progress).toHaveAttribute(
    "aria-valuetext",
    "Downloading · 32% · 212 MB / 671 MB",
  );
  expect(progress).toHaveAttribute("aria-valuenow", "32");
  act(() =>
    useDownloads.getState().update({
      id: "parakeet-v3",
      state: "paused",
      received_bytes: 212000000,
      total_bytes: 671000000,
      bytes_per_sec: 0,
      eta_seconds: null,
      error: null,
    }),
  );
  expect(screen.getByText("Download paused")).toHaveAttribute(
    "aria-live",
    "polite",
  );
});
it("supports arrows, Space and Enter in the model radiogroup", async () => {
  data = structuredClone(testModels);
  const select = vi.fn();
  mount(select);
  const first = await screen.findByRole("radio", { name: "Parakeet" });
  first.focus();
  await userEvent.keyboard("{ArrowDown}");
  expect(screen.getByRole("radio", { name: "Small and quick" })).toHaveFocus();
  expect(select).toHaveBeenCalledWith("parakeet-110m");
  await userEvent.keyboard("{Enter}");
  expect(select).toHaveBeenLastCalledWith("parakeet-110m");
});
it("exposes hidden models but disables hardware- and component-blocked downloads", async () => {
  data = structuredClone(testModels);
  data.models[2].visible = false;
  data.models[2].disabled_reason = "Needs 8 GB memory";
  data.models[3].disabled_reason = "Needs an extra component.";
  mount();
  await userEvent.click(
    await screen.findByRole("button", { name: "Show all models (1)" }),
  );
  expect(screen.getByText("Needs 8 GB memory")).toBeInTheDocument();
  expect(
    screen.getByRole("button", { name: "Download Cohere Transcribe (2026)" }),
  ).toBeDisabled();
  expect(
    screen.getByRole("button", { name: "Download Any language" }),
  ).toBeDisabled();
  expect(
    screen.getByRole("button", { name: "How to add it" }),
  ).toBeInTheDocument();
});
it.each([
  ["cohere-transcribe-2.0-nano", "Cohere Transcribe 2 Nano", 527797280, 1536, "1.5 GiB"],
  ["cohere-transcribe-2.0", "Cohere Transcribe 2", 2352361856, 4096, "4 GiB"],
])("offers %s as a separate download without switching models", async (id, label, bytes, memory, display) => {
  data.models = [{
    ...data.models[0], id, label, download_bytes: bytes, disk_bytes: bytes,
    total_bytes: bytes, min_ram_available_mb: memory, wer: {},
  }];
  mount();
  await userEvent.click(await screen.findByText("Details"));
  expect(screen.getByText(`Needs at least ${display} free to load`)).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: `Download ${label}` }));
  expect(ipc).toHaveBeenCalledWith("models.download", { id });
  expect(ipc).not.toHaveBeenCalledWith("models.use", expect.anything());
});
it("keeps jargon out of primary model views", async () => {
  data = structuredClone(testModels);
  const { container } = mount();
  await screen.findByRole("radiogroup");
  const clone = container.cloneNode(true) as HTMLElement;
  clone.querySelectorAll("details").forEach((node) => node.remove());
  expect(clone.textContent).not.toMatch(/WER|int8|ONNX|sherpa|CTranslate/);
});

it("uses an installed model without authorizing a download", async () => {
  data.models[0].state = "installed";
  mount();
  await userEvent.click(await screen.findByRole("radio"));
  expect(ipc).not.toHaveBeenCalledWith("models.use", expect.anything());
  await userEvent.click(await screen.findByRole("button", { name: "Use" }));
  await waitFor(() =>
    expect(ipc).toHaveBeenCalledWith("models.use", { id: "parakeet-v3" }),
  );
  expect(ipc).not.toHaveBeenCalledWith("models.download", expect.anything());
});

it("has no detectable semantic accessibility violations in the local picker", async () => {
  data = structuredClone(testModels);
  const { container } = mount();
  await screen.findByRole("radiogroup");
  const result = await axe.run(container, {
    rules: { "color-contrast": { enabled: false } },
  });
  expect(result.violations.map((violation) => violation.id)).toEqual([]);
});
