// Enkel falsk sanger i TS for utvikling i nettleser. Ikke poengregler: Rust gjør det på ekte.
import type { LineView, NoteView } from "@salmestar/protocol";
import { noteAt } from "../game/timeline";
import { hash01 } from "./rng";

export interface SingerFrame {
  midi: number | null;
  /** Ligger tonen innenfor toleransen til en tone som teller? */
  hit: boolean;
  /** Noten som tonen ble regnet mot, om vi var inne i en. */
  note: NoteView | null;
}

/** Noter som gir poeng for treff (frie noter teller ikke, rap teller når det er stemme). */
export const scores = (n: NoteView): boolean => n.kind !== "freestyle";

/**
 * Lager en tonehøydeverdi for hvert tidspunkt. Alt er avledet av `seed` og tiden (ingen tilstand),
 * så samme spiller synger likt hver gang.
 * - `accuracy` er sannsynligheten for at en note blir sunget riktig (resten er stille eller feil tone).
 * - Riktige noter får vibrato og en liten innsving i starten.
 */
export function singerFrame(lines: readonly LineView[], t: number, accuracy: number, seed: number): SingerFrame {
  const note = noteAt(lines, t);
  if (!note) {
    // Av og til litt støy mellom notene (pust, «mm»).
    const noisy = hash01(seed, 7, Math.floor(t / 200)) < 0.05;
    return { midi: noisy ? 50 + hash01(seed, 8, Math.floor(t / 200)) * 20 : null, hit: false, note: null };
  }
  const u = hash01(seed, note.startMs, note.midi);
  const into = t - note.startMs;
  // Alle trenger litt tid på å treffe tonen.
  const onset = 50 + hash01(seed, note.startMs, 99) * 80;
  if (u >= accuracy) {
    if (hash01(seed, note.startMs, 3) < 0.4) return { midi: null, hit: false, note }; // stille
    const off = (hash01(seed, note.startMs, 5) < 0.5 ? -1 : 1) * (3 + Math.floor(hash01(seed, note.startMs, 6) * 3));
    return { midi: note.midi + off, hit: false, note };
  }
  if (into < onset) return { midi: null, hit: false, note };
  const scoop = into < onset + 120 ? -1.2 * (1 - (into - onset) / 120) : 0;
  const vibrato = 0.25 * Math.sin(t / 55) * Math.min(1, into / 600);
  const midi = note.midi + scoop + vibrato;
  // Rap trenger bare stemme; frie noter gir ingen poeng.
  const hit = scores(note) && (note.kind === "rap" || note.kind === "goldenRap" || Math.abs(midi - note.midi) <= 1);
  return { midi, hit, note };
}
