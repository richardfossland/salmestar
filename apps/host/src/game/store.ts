import type { HostEvent } from "@salmestar/protocol";
import { SongClock } from "./clock";
import { applyEvent, createGameState, type GameState } from "./state";

/** Samler tilstand og sangklokke. Scenen leser herfra hver frame; feeden skriver hit. */
export class GameStore {
  readonly state: GameState = createGameState();
  readonly clock = new SongClock();

  /** `wallMs` er `performance.now()` da hendelsen kom. */
  dispatch(event: HostEvent, wallMs: number): void {
    if (event.type === "songLoaded") this.clock.reset(0, wallMs);
    if (event.type === "tick") this.clock.tick(event.songMs, wallMs);
    applyEvent(this.state, event, this.clock.now(wallMs));
  }

  /** Sangtid å tegne for nå. */
  now(wallMs: number): number {
    return this.state.phase === "idle" ? 0 : this.clock.now(wallMs);
  }
}
