// Ren logikk: hvilken tekstlinje som vises, og hvor stavelsesmarkøren står.
import type { LineView, NoteView } from "@salmestar/protocol";

export type LinePhase =
  /** Linjen er neste og har ikke startet. */
  | "upcoming"
  /** Linjen synges nå. */
  | "active"
  /** Linjen er ferdig, men står igjen en liten stund. */
  | "hold";

export interface DisplayLine {
  index: number;
  /** Linjen under den aktive, om den finnes. */
  nextIndex: number | null;
  phase: LinePhase;
}

/** Hvor lenge en ferdig linje blir stående hvis neste ikke har startet. */
export const LINE_HOLD_MS = 350;

/**
 * Hvilken linje skal vises som «nå»-linje på tidspunktet `t`?
 * Vi bytter til neste linje så snart den starter, eller når den forrige har stått ferdig en kort stund.
 * Før første linje vises første linje som kommende. Etter siste står siste igjen.
 */
export function displayLine(lines: readonly LineView[], t: number, holdMs = LINE_HOLD_MS): DisplayLine | null {
  const n = lines.length;
  if (n === 0) return null;
  let i = 0;
  while (i < n - 1 && t >= lines[i]!.endMs + holdMs) i++;
  // Neste linje har startet mens den forrige står i «hold».
  while (i < n - 1 && t >= lines[i + 1]!.startMs) i++;
  const line = lines[i]!;
  const phase: LinePhase = t < line.startMs ? "upcoming" : t < line.endMs ? "active" : "hold";
  return { index: i, nextIndex: i + 1 < n ? i + 1 : null, phase };
}

/** Hvor langt (0–1) en stavelse er sunget. */
export function syllableProgress(note: Pick<NoteView, "startMs" | "endMs">, t: number): number {
  const d = note.endMs - note.startMs;
  if (d <= 0) return t >= note.startMs ? 1 : 0;
  return Math.max(0, Math.min(1, (t - note.startMs) / d));
}

export interface MarkerPosition {
  /** Stavelser før denne er ferdige (helt uthevet). */
  index: number;
  /** Fremdrift 0–1 i stavelse `index`. Stavelser etter er ikke startet. */
  progress: number;
}

/**
 * Stavelsesmarkøren: indeksen til stavelsen som synges (eller neste som kommer),
 * og hvor langt i den vi er. Mellom to stavelser står markøren på starten av den neste.
 * Returnerer `index === notes.length` når alt er sunget.
 */
export function markerPosition(notes: readonly NoteView[], t: number): MarkerPosition {
  for (let i = 0; i < notes.length; i++) {
    const n = notes[i]!;
    if (t < n.endMs) return { index: i, progress: syllableProgress(n, t) };
  }
  return { index: notes.length, progress: 0 };
}

export interface SyllableBox {
  /** x for første synlige tegn (etter ledende mellomrom). */
  x: number;
  /** Bredde på synlig tekst. */
  width: number;
  /** Teksten som tegnes (uten mellomrom i endene). */
  text: string;
}

/**
 * Plasserer stavelsene på en linje. `measure` gir bredden på en streng i valgt font,
 * slik at mellomrom i stavelsesteksten (UltraStar legger dem i teksten) blir riktig.
 */
export function layoutSyllables(texts: readonly string[], measure: (s: string) => number): SyllableBox[] {
  const boxes: SyllableBox[] = [];
  let prefix = "";
  for (const raw of texts) {
    const lead = raw.length - raw.trimStart().length;
    const visible = raw.trim();
    const x = measure(prefix + raw.slice(0, lead));
    const end = measure(prefix + raw.slice(0, lead) + visible);
    boxes.push({ x, width: Math.max(0, end - x), text: visible });
    prefix += raw;
  }
  return boxes;
}

/** Hele linjeteksten, til visning av «neste linje». */
export const lineText = (line: LineView): string =>
  line.notes
    .map((n) => n.text)
    .join("")
    .replace(/\s+/g, " ")
    .trim();
