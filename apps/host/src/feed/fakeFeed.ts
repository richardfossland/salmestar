import type { HostEvent } from "@salmestar/protocol";
import { SCENARIOS, type ScenarioId } from "./demoSongs";
import { FakeSession } from "./fakeSession";
import type { GameFeed, HostEventHandler } from "./types";

export interface FakeFeedOptions {
  scenario?: ScenarioId;
  /** Avspillingshastighet (1 = sanntid). */
  speed?: number;
  /** Start på nytt når sangen er ferdig (etter en kort pause). */
  loop?: boolean;
  /** Tid mellom hver tikk i ms. */
  tickMs?: number;
  /** Pause før omstart når `loop` er på. */
  loopDelayMs?: number;
  /** Klokke og tidtaker kan byttes i tester. */
  now?: () => number;
}

export interface FakeFeed extends GameFeed {
  readonly kind: "fake";
  readonly scenario: ScenarioId;
  readonly speed: number;
  /** Starter sangen på nytt, eventuelt med et annet oppsett. */
  restart(scenario?: ScenarioId): void;
  setSpeed(speed: number): void;
  setPaused(paused: boolean): void;
  readonly paused: boolean;
}

/**
 * Spiller av en demosang med egen klokke og en falsk sanger, så skjermen kan utvikles uten Rust.
 * `subscribe` starter spillet; avmelding stopper det.
 */
export function createFakeFeed(opts: FakeFeedOptions = {}): FakeFeed {
  const tickMs = opts.tickMs ?? 1000 / 60;
  const now = opts.now ?? (() => performance.now());
  let scenario: ScenarioId = opts.scenario ?? "four";
  let speed = opts.speed ?? 1;
  let paused = false;
  const handlers = new Set<HostEventHandler>();
  let timer: ReturnType<typeof setInterval> | null = null;
  let restartTimer: ReturnType<typeof setTimeout> | null = null;
  let session: FakeSession | null = null;
  let songMs = 0;
  let lastWall = 0;

  const emit = (events: HostEvent[]) => {
    for (const e of events) for (const h of handlers) h(e);
  };

  const begin = () => {
    if (restartTimer) clearTimeout(restartTimer);
    restartTimer = null;
    session = new FakeSession(SCENARIOS[scenario]);
    songMs = 0;
    lastWall = now();
    emit(session.start());
    emit(session.advance(0));
  };

  const step = () => {
    if (!session) return;
    const t = now();
    // Ikke «ta igjen» mer enn 250 ms om fanen har vært i dvale.
    const dt = Math.min(250, t - lastWall) * speed;
    lastWall = t;
    if (paused || session.done) return;
    songMs += dt;
    emit(session.advance(songMs));
    if (session.done && opts.loop) {
      restartTimer = setTimeout(begin, opts.loopDelayMs ?? 6000);
    }
  };

  return {
    kind: "fake",
    get scenario() {
      return scenario;
    },
    get speed() {
      return speed;
    },
    get paused() {
      return paused;
    },
    subscribe(handler) {
      handlers.add(handler);
      if (handlers.size === 1) {
        begin();
        timer = setInterval(step, tickMs);
      } else if (session) {
        // Senere abonnenter får se sangen fra starten av.
        handler(session.start()[0]!);
      }
      return () => {
        handlers.delete(handler);
        if (handlers.size === 0) {
          if (timer) clearInterval(timer);
          if (restartTimer) clearTimeout(restartTimer);
          timer = null;
          restartTimer = null;
          session = null;
        }
      };
    },
    restart(next) {
      if (next) scenario = next;
      if (handlers.size > 0) begin();
    },
    setSpeed(s) {
      speed = Math.max(0.1, Math.min(8, s));
    },
    setPaused(p) {
      paused = p;
      lastWall = now();
    },
  };
}
