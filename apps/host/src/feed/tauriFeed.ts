import { invoke } from "@tauri-apps/api/core";
import { listen, type EventCallback, type UnlistenFn } from "@tauri-apps/api/event";
import { HOST_EVENT, type HostEvent } from "@salmestar/protocol";
import type { GameFeed, HostEventHandler } from "./types";

type ListenFn = <T>(event: string, handler: EventCallback<T>) => Promise<UnlistenFn>;

/** Navnet på Tauri-kommandoen skjermen kaller når den lytter på HOST_EVENT. */
export const HOST_READY_COMMAND = "host_ready";

/**
 * Tauri spiller ikke av hendelser på nytt. Rust må derfor vente på `host_ready` før den sender
 * `SongLoaded` (og sende den på nytt om skjermen lastes om). TODO (koordinatoren): registrer
 * kommandoen `host_ready` i src-tauri og send gjeldende `SongLoaded` + tilstand som svar.
 * Til den finnes, feiler kallet stille (én advarsel i konsollen).
 */
const defaultReady = (): Promise<unknown> => invoke(HOST_READY_COMMAND);

/**
 * Lytter på Tauri-hendelsen `HOST_EVENT` som Rust sender `HostEvent`-er på.
 * `listenFn` og `readyFn` kan byttes ut i tester.
 */
export function createTauriFeed(listenFn: ListenFn = listen, readyFn: () => Promise<unknown> = defaultReady): GameFeed {
  return {
    kind: "tauri",
    subscribe(handler: HostEventHandler) {
      let stopped = false;
      let unlisten: UnlistenFn | null = null;
      listenFn<HostEvent>(HOST_EVENT, (e) => {
        if (!stopped) handler(e.payload);
      })
        .then(
          (fn) => {
            // Avmeldt før lytteren var klar.
            if (stopped) {
              fn();
              return;
            }
            unlisten = fn;
            // Først nå kan Rust trygt sende SongLoaded.
            return readyFn().catch((err) =>
              console.warn(`Kommandoen «${HOST_READY_COMMAND}» finnes ikke ennå (TODO i Rust), eller feilet:`, err),
            );
          },
          (err) => console.error("Kunne ikke lytte på HOST_EVENT", err),
        )
        .catch(() => {});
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
