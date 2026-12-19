import { listen, type EventCallback, type UnlistenFn } from "@tauri-apps/api/event";
import { HOST_EVENT, type HostEvent } from "@salmestar/protocol";
import type { GameFeed, HostEventHandler } from "./types";

type ListenFn = <T>(event: string, handler: EventCallback<T>) => Promise<UnlistenFn>;

/**
 * Lytter på Tauri-hendelsen `HOST_EVENT` som Rust sender `HostEvent`-er på.
 * `listenFn` kan byttes ut i tester.
 */
export function createTauriFeed(listenFn: ListenFn = listen): GameFeed {
  return {
    kind: "tauri",
    subscribe(handler: HostEventHandler) {
      let stopped = false;
      let unlisten: UnlistenFn | null = null;
      listenFn<HostEvent>(HOST_EVENT, (e) => {
        if (!stopped) handler(e.payload);
      }).then(
        (fn) => {
          // Avmeldt før lytteren var klar.
          if (stopped) fn();
          else unlisten = fn;
        },
        (err) => console.error("Kunne ikke lytte på HOST_EVENT", err),
      );
      return () => {
        stopped = true;
        unlisten?.();
        unlisten = null;
      };
    },
  };
}

/** Kjører vi inne i Tauri-webview? */
export const isTauri = (): boolean => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
