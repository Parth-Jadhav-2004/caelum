import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { dayLabel, TranscriptList } from "./transcript";
import { TooltipProvider } from "./ui/tooltip";
it("labels days in local time across month and year boundaries", () => {
  const now = new Date(2026, 0, 1, 12);
  expect(dayLabel(new Date(2026, 0, 1, 1).toISOString(), now)).toBe("Today");
  expect(dayLabel(new Date(2025, 11, 31, 23).toISOString(), now)).toBe(
    "Yesterday",
  );
  expect(dayLabel(new Date(2025, 11, 30, 23).toISOString(), now)).not.toBe(
    "Yesterday",
  );
});
it("preserves list line breaks in the preview and expanded transcript", async () => {
  render(
    <TooltipProvider>
      <TranscriptList
        entries={[
          {
            id: "1",
            created_at: new Date().toISOString(),
            final_transcript: "- Check Windows\n- Check Linux\n- Check macOS",
            word_count: 6,
            duration_ms: 1500,
            refined: 0,
            copied: 0,
          },
        ]}
      />
    </TooltipProvider>,
  );
  expect(screen.getByRole("heading", { name: "Today" })).toBeInTheDocument();
  const transcript = screen.getByRole("paragraph");
  expect(transcript).toHaveClass("whitespace-pre-wrap", "line-clamp-2");
  expect(transcript.textContent?.split("\n")).toHaveLength(3);
  expect(screen.queryByText("6 words")).not.toBeInTheDocument();
  await userEvent.click(
    screen.getByRole("button", { name: "Show dictation details" }),
  );
  expect(transcript).toHaveClass("whitespace-pre-wrap");
  expect(transcript).not.toHaveClass("line-clamp-2");
  expect(screen.getByText("6 words")).toBeInTheDocument();
  expect(screen.getByText("Unrefined")).toBeInTheDocument();
  await userEvent.keyboard("{Enter}");
  expect(screen.queryByText("6 words")).not.toBeInTheDocument();
});

it("exposes selectable transcript words as text, independently of the details button", () => {
  render(
    <TooltipProvider>
      <TranscriptList
        entries={[
          {
            id: "1",
            created_at: new Date().toISOString(),
            final_transcript: "Words a screen reader can read",
            word_count: 7,
            duration_ms: 1000,
            refined: 1,
            copied: 0,
          },
        ]}
      />
    </TooltipProvider>,
  );
  expect(screen.getByRole("paragraph")).toHaveTextContent(
    "Words a screen reader can read",
  );
  expect(screen.getByRole("paragraph")).toBeVisible();
  expect(
    screen.getByRole("button", { name: "Show dictation details" }),
  ).not.toHaveTextContent("Words a screen reader can read");
});
it("keeps the refinement explanation visible with its metadata", async () => {
  render(
    <TooltipProvider>
      <TranscriptList
        entries={[
          {
            id: "1",
            created_at: new Date().toISOString(),
            final_transcript: "Raw words",
            word_count: 2,
            duration_ms: 1000,
            refined: 0,
            copied: 0,
          },
        ]}
      />
    </TooltipProvider>,
  );
  await userEvent.click(
    screen.getByRole("button", { name: "Show dictation details" }),
  );
  expect(
    screen.getByText(/Online refinement was skipped or unavailable/),
  ).toBeVisible();
  expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
});
