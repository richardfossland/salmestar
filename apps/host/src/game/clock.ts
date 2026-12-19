// Skjermens lokale sangklokke. Rust er hovedklokka (HostEvent::Tick, ca. 60 Hz); vi interpolerer
// mellom tikkene så notene ruller jevnt selv om hendelsene kommer litt ujevnt.

/** Hvor langt forbi siste tikk vi gjetter videre (stopper når tikkene uteblir). */
export const MAX_EXTRAPOLATION_MS = 120;
/**
 * Hopp i sangtid større enn dette regnes som søk (bakover eller fremover).
 * Klokka snapper rett dit, og `state.ts` tømmer tonekurver ved hopp bakover.
 */
export const SEEK_THRESHOLD_MS = 250;

export class SongClock {
  private tickSongMs = 0;
  private tickWall = 0;
  private shown = 0;
  private started = false;
  /** To tikk på rad med samme `songMs`: sangen står stille (pause). */
  private frozen = false;

  /** Rust har sendt `Tick`. `wallMs` er `performance.now()`. */
  tick(songMs: number, wallMs: number): void {
    // Under pause sender Rust frosne tikk (samme songMs) ca. hvert 100. ms.
    this.frozen = this.started && songMs === this.tickSongMs;
    this.tickSongMs = songMs;
    this.tickWall = wallMs;
    if (!this.started) {
      this.shown = songMs;
      this.started = true;
    }
  }

  reset(songMs = 0, wallMs = 0): void {
    this.tickSongMs = songMs;
    this.tickWall = wallMs;
    this.shown = songMs;
    this.started = false;
    this.frozen = false;
  }

  /** Sangtid å tegne for i dette bildet. Aldri baklengs, bortsett fra ved søk og når pausen oppdages. */
  now(wallMs: number): number {
    if (this.frozen) {
      this.shown = this.tickSongMs;
      return this.shown;
    }
    const extra = Math.max(0, Math.min(MAX_EXTRAPOLATION_MS, wallMs - this.tickWall));
    const estimate = this.tickSongMs + extra;
    if (Math.abs(estimate - this.shown) > SEEK_THRESHOLD_MS) this.shown = estimate;
    else if (estimate > this.shown) this.shown = estimate;
    return this.shown;
  }
}
