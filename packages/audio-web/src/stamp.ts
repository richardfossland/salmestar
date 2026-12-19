import type { PitchFrame } from "@salmestar/protocol";

/** Måling fra workleten. `centerTime` er render-tid (s) for midten av analysevinduet. */
export interface RawPitch {
  midi: number | null;
  hz: number;
  clarity: number;
  rms: number;
  centerTime: number;
}

/** Gjør render-tid (s) om til sangtid (ms). Både `SongClock` og `OffsetClock` har `songMsAtRender`. */
export interface RenderToSong {
  songMsAtRender(renderSec: number): number;
}

/** Stempler en måling med sangtid og lager en `PitchFrame`. */
export function stampFrame(raw: RawPitch, playerId: string, clock: RenderToSong): PitchFrame {
  return {
    playerId,
    t: clock.songMsAtRender(raw.centerTime),
    midi: raw.midi !== null && Number.isFinite(raw.midi) ? raw.midi : null,
    clarity: clamp01(raw.clarity),
    rms: clamp01(raw.rms),
  };
}

function clamp01(x: number): number {
  return Number.isFinite(x) ? Math.min(1, Math.max(0, x)) : 0;
}
