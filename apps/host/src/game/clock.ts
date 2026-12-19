// Skjermens lokale sangklokke. Rust er hovedklokka (HostEvent::Tick, ca. 60 Hz); vi interpolerer
// mellom tikkene så notene ruller jevnt selv om hendelsene kommer litt ujevnt.

/** Hvor langt forbi siste tikk vi gjetter videre (stopper når tikkene uteblir, f.eks. pause). */
export const MAX_EXTRAPOLATION_MS = 120;
/** Hopp større enn dette regnes som søk, og vi snapper rett dit. */
export const SNAP_THRESHOLD_MS = 250;

export class SongClock {
  private tickSongMs = 0;
  private tickWall = 0;
  private shown = 0;
  private started = false;

  /** Rust har sendt `Tick`. `wallMs` er `performance.now()`. */
  tick(songMs: number, wallMs: number): void {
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
  }

  /** Sangtid å tegne for i dette bildet. Aldri baklengs, bortsett fra ved søk. */
  now(wallMs: number): number {
    const extra = Math.max(0, Math.min(MAX_EXTRAPOLATION_MS, wallMs - this.tickWall));
    const estimate = this.tickSongMs + extra;
    if (Math.abs(estimate - this.shown) > SNAP_THRESHOLD_MS) this.shown = estimate;
    else if (estimate > this.shown) this.shown = estimate;
    return this.shown;
  }
}
