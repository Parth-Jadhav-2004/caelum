import { createContext } from "react";
import type { Config } from "./ipc";

export const CorrectionSettings = createContext<{
  config: Config;
  commit: (next: Config) => Promise<void>;
} | null>(null);
