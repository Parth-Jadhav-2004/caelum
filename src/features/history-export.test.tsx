import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { save } from "@tauri-apps/plugin-dialog";
import { afterEach, expect, it, vi } from "vitest";
import { ipc } from "@/lib/ipc";
import { testConfig } from "@/test-config";
import { History, HistoryTools } from "./history";

vi.mock("@/lib/ipc", () => ({ ipc: vi.fn(), errorText: String }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn() }));
afterEach(() => vi.clearAllMocks());

it.each(["history", "settings"])(
  "discloses plaintext %s export and writes only to an explicitly selected destination",
  async (location) => {
    vi.mocked(ipc).mockImplementation((async (method: string) => {
      if (method === "bootstrap") return { config: testConfig };
      return [];
    }) as typeof ipc);
    render(
      <QueryClientProvider client={new QueryClient()}>
        {location === "history" ? <History /> : <HistoryTools />}
      </QueryClientProvider>,
    );
    if (location === "history") {
      await userEvent.click(screen.getByLabelText("History actions"));
    }
    expect(
      screen.getByText(/Exports contain unencrypted transcripts/),
    ).toBeVisible();
    vi.mocked(save).mockResolvedValueOnce(null);
    await userEvent.click(screen.getByRole("button", { name: "Export" }));
    expect(save).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "Export unencrypted transcript history",
      }),
    );
    expect(
      vi.mocked(ipc).mock.calls.some(([method]) => method === "history.export"),
    ).toBe(false);

    vi.mocked(save).mockResolvedValueOnce("/private/transcripts.jsonl");
    await userEvent.click(screen.getByRole("button", { name: "Export" }));
    await waitFor(() =>
      expect(ipc).toHaveBeenCalledWith("history.export", {
        path: "/private/transcripts.jsonl",
      }),
    );
    expect(
      vi
        .mocked(ipc)
        .mock.calls.filter(([method]) => method === "history.export"),
    ).toHaveLength(1);
  },
);
