// Ren logikk: tid → x, MIDI → y og hvilke noter som er synlige. Ingen Pixi her.
import type { LineView, NoteView } from "@salmestar/protocol";

/** Tidsaksen til én notebane. `nowFrac` er hvor «nå»-streken står (0–1 av bredden). */
export interface Viewport {
  x: number;
  width: number;
  nowFrac: number;
  /** Hvor mange ms hele bredden dekker. */
  windowMs: number;
}

export const pxPerMs = (vp: Viewport): number => vp.width / vp.windowMs;

export const nowX = (vp: Viewport): number => vp.x + vp.width * vp.nowFrac;

export function timeToX(t: number, now: number, vp: Viewport): number {
  return nowX(vp) + (t - now) * pxPerMs(vp);
}

export function xToTime(x: number, now: number, vp: Viewport): number {
  return now + (x - nowX(vp)) / pxPerMs(vp);
}

/** Tidsrommet som er synlig i banen: [fra, til]. */
export function visibleRange(now: number, vp: Viewport): [number, number] {
  return [xToTime(vp.x, now, vp), xToTime(vp.x + vp.width, now, vp)];
}

/** Rader i tonehøydeaksen (helt MIDI-toner). `min` og `max` er inkluderende. */
export interface PitchRange {
  min: number;
  max: number;
}

export const rowCount = (r: PitchRange): number => r.max - r.min + 1;

/**
 * Tonehøydeområdet til en stemme, med litt luft og en minstehøyde så en sang med få toner
 * ikke får kjempestore noter. Oktav er allerede flyttet av Rust, så vi bruker MIDI som den er.
 */
export function trackPitchRange(lines: readonly LineView[], pad = 1, minRows = 10): PitchRange {
  let lo = Infinity;
  let hi = -Infinity;
  for (const line of lines) {
    for (const n of line.notes) {
      if (n.midi < lo) lo = n.midi;
      if (n.midi > hi) hi = n.midi;
    }
  }
  if (!Number.isFinite(lo)) return { min: 55, max: 55 + minRows - 1 };
  let min = Math.floor(lo) - pad;
  let max = Math.ceil(hi) + pad;
  let extra = minRows - (max - min + 1);
  while (extra > 0) {
    // Fordel luft over og under, slik at melodien står midt i banen.
    if (extra % 2 === 1) max++;
    else min--;
    extra--;
  }
  return { min, max };
}

/** Høyden på én rad. */
export const rowHeight = (range: PitchRange, laneHeight: number): number => laneHeight / rowCount(range);

/** Notehøyde i piksler for en bane. */
export function noteHeight(range: PitchRange, laneHeight: number): number {
  const h = rowHeight(range, laneHeight) * 0.85;
  return Math.max(8, Math.min(30, h));
}

/** Sentrum (y) av raden til en MIDI-tone. Kan være brøk (tonekurven er glidende). */
export function midiToY(midi: number, range: PitchRange, top: number, laneHeight: number): number {
  const rh = rowHeight(range, laneHeight);
  return top + laneHeight - (midi - range.min + 0.5) * rh;
}

/** Binærsøk: første linje som slutter etter `t`. */
export function firstLineEndingAfter(lines: readonly LineView[], t: number): number {
  let lo = 0;
  let hi = lines.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid]!.endMs > t) hi = mid;
    else lo = mid + 1;
  }
  return lo;
}

/** Noter som overlapper [from, to]. Linjene er sortert på tid. */
export function visibleNotes(lines: readonly LineView[], from: number, to: number): NoteView[] {
  const out: NoteView[] = [];
  for (let i = firstLineEndingAfter(lines, from - 1); i < lines.length; i++) {
    const line = lines[i]!;
    if (line.startMs > to) break;
    for (const n of line.notes) {
      if (n.endMs >= from && n.startMs <= to) out.push(n);
    }
  }
  return out;
}

/** Noten som synges på tidspunktet `t`, om det finnes en. */
export function noteAt(lines: readonly LineView[], t: number): NoteView | null {
  for (let i = firstLineEndingAfter(lines, t - 1); i < lines.length; i++) {
    const line = lines[i]!;
    if (line.startMs > t) break;
    for (const n of line.notes) {
      if (t >= n.startMs && t < n.endMs) return n;
    }
  }
  return null;
}

/** Overlapp mellom to tidsintervaller, eller null. */
export function overlap(aStart: number, aEnd: number, bStart: number, bEnd: number): [number, number] | null {
  const s = Math.max(aStart, bStart);
  const e = Math.min(aEnd, bEnd);
  return e > s ? [s, e] : null;
}
