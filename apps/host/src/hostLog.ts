// Sender feil fra webvisningen til vertsloggen (Rust), så de synes uten utviklerverktøy.
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./feed";

export function hostLog(level: "info" | "warn" | "error", message: string): void {
  if (!isTauri()) return;
  invoke("host_log", { level, message }).catch(() => {});
}

export function installErrorForwarding(): void {
  if (!isTauri()) return;
  window.addEventListener("error", (e) => hostLog("error", `${e.message} (${e.filename}:${e.lineno})`));
  window.addEventListener("unhandledrejection", (e) => hostLog("error", `Uhåndtert: ${String(e.reason)}`));
  const orig = console.error.bind(console);
  console.error = (...args: unknown[]) => {
    hostLog("error", args.map(String).join(" "));
    orig(...args);
  };
  const origWarn = console.warn.bind(console);
  console.warn = (...args: unknown[]) => {
    hostLog("warn", args.map(String).join(" "));
    origWarn(...args);
  };
}
