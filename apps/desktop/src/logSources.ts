import { invoke } from "@tauri-apps/api/core";

/** capataz-core の LogSource と同じ形。 */
export type LogSource = {
  harness: "claude-code" | "codex";
  label: string;
  path: string;
} & (
  | { state: "found"; log_files: number; unreadable: number }
  | { state: "missing" }
  | { state: "unreadable"; reason: string }
);

export const fetchLogSources = () => invoke<LogSource[]>("log_sources");
