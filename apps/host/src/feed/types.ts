import type { HostEvent } from "@salmestar/protocol";

export type HostEventHandler = (event: HostEvent) => void;

/**
 * Kilden til `HostEvent`-er. Skjermen vet ikke om hendelsene kommer fra Rust (`tauriFeed`)
 * eller fra en falsk sanger i nettleseren (`fakeFeed`).
 */
export interface GameFeed {
  readonly kind: "tauri" | "fake";
  /** Begynner å levere hendelser til `handler`. Returnerer en funksjon som stopper levering. */
  subscribe(handler: HostEventHandler): () => void;
}
