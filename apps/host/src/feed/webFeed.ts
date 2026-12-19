import type { HostEvent, PitchFrame, SongView } from "@salmestar/protocol";
import type { GameFeed, HostEventHandler } from "./types";

/**
 * Poengmotoren. `WasmSession` fra `crates/salmestar-wasm/pkg` oppfyller dette grensesnittet
 * uten omveier. Feeden importerer ikke `pkg/` selv, så den kan typesjekkes og testes uten
 * at WASM er bygd (koordinatoren laster modulen og gir en fabrikk).
 */
export interface ScoringEngine {
  /** `HostEvent::SongLoaded` som JSON. */
  songLoadedJson(): string;
  /** `PitchFrame[]` som JSON. */
  pushFrames(framesJson: string): void;
  /** `HostEvent[]` som JSON for alle frames med `t <= songMs`. */
  tick(songMs: number): string;
  /** `HostEvent[]` som JSON, avsluttet med `Finished`. */
  finish(): string;
  setLatency(playerId: string, latencyMs: number): void;
  /** Frigjør WASM-minnet. */
  free?(): void;
}

/** Hvor frames kommer fra: vertens mikrofon (strøm F) eller reléet (strøm G). */
export interface FrameSource {
  /** Kaller `onFrames` med en eller flere frames. Returnerer en funksjon som stopper levering. */
  subscribe(onFrames: (frames: readonly PitchFrame[]) => void): () => void;
}

/** Sangklokka (strøm F: lydutgangens tid). */
export interface SongClock {
  /** Sangtid i ms nå. */
  songMs(): number;
  /** Sann når lyden har spilt ferdig. Sangen regnes som slutt ved det som kommer først av dette og `SongView.durationMs`. */
  hasEnded?(): boolean;
}

export interface WebFeedOptions {
  /** Lager en ny motor per runde (får ny sang, spillere og vanskelighetsgrad av koordinatoren). */
  createEngine: () => ScoringEngine;
  frames: FrameSource;
  clock: SongClock;
  /** Tid mellom hver tikk i ms (standard 1000/60). */
  tickMs?: number;
  /**
   * Hvor lenge feeden venter etter sangslutt før runden gjøres opp (standard 300 ms), så frames
   * fra mobiler med nettforsinkelse rekker fram og teller på siste note.
   */
  graceMs?: number;
  /** Byttbar i tester. */
  setInterval?: (fn: () => void, ms: number) => () => void;
}

/**
 * `kind: "web"` må legges til i `GameFeed.kind` i `types.ts` (koordinatorens fil) før feeden
 * kan tildeles `GameFeed` uten cast.
 */
export interface WebFeed extends Omit<GameFeed, "kind"> {
  readonly kind: "web";
  /** Kjører én tikk nå (brukes av tidtakeren og av tester). */
  step(): void;
  readonly finished: boolean;
  setLatency(playerId: string, latencyMs: number): void;
}

const defaultInterval = (fn: () => void, ms: number) => {
  const id = setInterval(fn, ms);
  return () => clearInterval(id);
};

/**
 * Driver skjermen fra WASM-poengmotoren: frames inn, `HostEvent`-er ut, akkurat som `tauriFeed`
 * leverer dem. Selve skjermen vet ikke forskjellen. `subscribe` starter runden; avmelding
 * av siste lytter stopper den og frigjør motoren.
 */
export function createWebFeed(opts: WebFeedOptions): WebFeed {
  const tickMs = opts.tickMs ?? 1000 / 60;
  const graceMs = opts.graceMs ?? 300;
  const startTimer = opts.setInterval ?? defaultInterval;
  const handlers = new Set<HostEventHandler>();
  let engine: ScoringEngine | null = null;
  let songLoaded: HostEvent | null = null;
  let durationMs = 0;
  let stopTimer: (() => void) | null = null;
  let stopFrames: (() => void) | null = null;
  let finished = false;
  /** Ms gått siden sangslutt ble oppdaget (`null` før slutt). Telles i tikker, ikke sangtid,
   * fordi sangklokka kan stå stille når lyden er ferdig. */
  let sinceEndMs: number | null = null;

  const emit = (events: readonly HostEvent[]) => {
    for (const e of events) for (const h of handlers) h(e);
  };

  const finish = () => {
    if (!engine || finished) return;
    finished = true;
    stopTimer?.();
    stopFrames?.();
    stopTimer = stopFrames = null;
    emit(JSON.parse(engine.finish()) as HostEvent[]);
  };

  const step = () => {
    if (!engine || finished) return;
    const t = opts.clock.songMs();
    emit([{ type: "tick", songMs: t }]);
    emit(JSON.parse(engine.tick(t)) as HostEvent[]);
    const ended = t >= durationMs || (opts.clock.hasEnded?.() ?? false);
    if (!ended) return;
    sinceEndMs = sinceEndMs === null ? 0 : sinceEndMs + tickMs;
    if (sinceEndMs >= graceMs) finish();
  };

  const begin = () => {
    finished = false;
    sinceEndMs = null;
    engine = opts.createEngine();
    songLoaded = JSON.parse(engine.songLoadedJson()) as HostEvent;
    durationMs = songLoaded.type === "songLoaded" ? (songLoaded.song as SongView).durationMs : 0;
    const e = engine;
    stopFrames = opts.frames.subscribe((frames) => {
      if (frames.length > 0 && !finished) e.pushFrames(JSON.stringify(frames));
    });
    emit([songLoaded]);
    stopTimer = startTimer(step, tickMs);
  };

  const end = () => {
    stopTimer?.();
    stopFrames?.();
    stopTimer = stopFrames = null;
    engine?.free?.();
    engine = null;
    songLoaded = null;
  };

  return {
    kind: "web",
    get finished() {
      return finished;
    },
    subscribe(handler) {
      handlers.add(handler);
      if (handlers.size === 1) begin();
      else if (songLoaded) handler(songLoaded); // senere lyttere får se sangen fra starten av
      return () => {
        handlers.delete(handler);
        if (handlers.size === 0) end();
      };
    },
    step,
    setLatency(playerId, latencyMs) {
      engine?.setLatency(playerId, latencyMs);
    },
  };
}
