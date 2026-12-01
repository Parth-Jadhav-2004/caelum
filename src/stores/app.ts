import { create } from "zustand";
import type { Status } from "@/lib/ipc";
export type Page =
  "dictionary" | "home" | "statistics" | "history" | "settings" | "setup" | "styles";
interface AppState {
  page: Page;
  settingsGroup: string;
  updateNotice: { channel: string; version: string; queued?: true } | null;
  openSettings: (group: string) => void;
  status: Status | null;
  engineError: string | null;
  setEngineError: (message: string | null) => void;
  navigate: (page: Page) => void;
  setStatus: (status: Status | null) => void;
}
export const useApp = create<AppState>((set) => ({
  page: "home",
  settingsGroup: "General",
  updateNotice: null,
  openSettings: (settingsGroup) => set({ page: "settings", settingsGroup }),
  status: null,
  engineError: null,
  setEngineError: (engineError) => set({ engineError }),
  navigate: (page) => set({ page }),
  setStatus: (status) => set({ status }),
}));
