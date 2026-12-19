// Syntetiske sanger og spillere til `fakeFeed`. Bare utviklingsdata, ingen ekte salmer.
import type { LineView, Lane, NoteKind, NoteView, Player, SongView } from "@salmestar/protocol";

type Syl = [text: string, midi: number, beats: number, kind?: NoteKind];

const BEAT_MS = 480;

/** Bygger en linje av stavelser som følger rett etter hverandre. Slutten av linjen = slutten på siste note. */
function mkLine(startMs: number, syls: readonly Syl[]): LineView {
  let t = startMs;
  const notes: NoteView[] = syls.map(([text, midi, beats, kind]) => {
    const n: NoteView = { startMs: t, endMs: t + beats * BEAT_MS, midi, kind: kind ?? "normal", text };
    t = n.endMs;
    return n;
  });
  return { startMs, endMs: t, notes };
}

/** Legger linjer etter hverandre med `restBeats` pause mellom. */
function sequence(startMs: number, rest: number, lines: readonly (readonly Syl[])[]): LineView[] {
  let t = startMs;
  return lines.map((syls) => {
    const l = mkLine(t, syls);
    t = l.endMs + rest * BEAT_MS;
    return l;
  });
}

const SOLO_LINES: Syl[][] = [
  [["Nå ", 64, 1], ["skal ", 67, 1], ["vi ", 67, 1], ["syn", 69, 1], ["ge ", 67, 1], ["sam", 64, 1], ["men", 62, 2]],
  [["Lys ", 69, 1], ["i ", 67, 1], ["vin", 65, 1], ["du", 64, 1], ["et ", 60, 1], ["i ", 62, 1], ["kveld", 64, 2, "golden"]],
  [["Hal", 60, 1], ["le", 64, 1], ["lu", 67, 1], ["jah ", 72, 2, "golden"], ["hal", 69, 1], ["le", 67, 1], ["lu", 65, 1], ["jah", 64, 2]],
  [["Her ", 62, 1, "rap"], ["kom", 62, 1, "rap"], ["mer ", 62, 1, "rap"], ["en ", 62, 1, "rap"], ["rap", 62, 1, "goldenRap"], ["lin", 62, 1, "rap"], ["je", 62, 1, "rap"]],
  [["Mm ", 60, 2, "freestyle"], ["så ", 67, 1], ["høyt ", 71, 1], ["som ", 72, 1], ["tak", 74, 2], ["et ", 72, 1], ["går", 69, 2]],
  [["Hal", 60, 1], ["le", 64, 1], ["lu", 67, 1], ["jah ", 72, 2], ["hal", 69, 1], ["le", 67, 1], ["lu", 65, 1], ["jah", 62, 2]],
  [["A", 67, 2], ["men ", 64, 2], ["og ", 62, 1], ["a", 64, 1], ["men", 60, 4, "golden"]],
];

/** Solo og fireroms-sang: én stemme. */
export const DEMO_SOLO: SongView = (() => {
  const lines = sequence(2500, 2, SOLO_LINES);
  return {
    id: "dev-solo",
    title: "Lys i vinduet",
    artist: "Utviklingssang",
    durationMs: lines[lines.length - 1]!.endMs + 2500,
    theme: "kirkeglass",
    tracks: [lines],
  };
})();

const DUET_A: Syl[][] = [
  [["Jeg ", 64, 1], ["sy", 67, 1], ["nger ", 69, 1], ["først", 67, 2]],
  [["Hal", 60, 1], ["le", 64, 1], ["lu", 67, 1], ["jah ", 72, 2, "golden"], ["nå", 69, 2]],
  [["Sam", 62, 1], ["men ", 64, 1], ["i ", 65, 1], ["kor", 67, 3]],
  [["A", 67, 2], ["men ", 64, 2], ["a", 62, 1], ["men", 60, 4, "golden"]],
];
const DUET_B: Syl[][] = [
  [["Og ", 55, 1], ["jeg ", 59, 1], ["svar", 62, 1], ["er ", 60, 1], ["der", 57, 2]],
  [["Mm ", 55, 2, "freestyle"], ["lav ", 57, 1], ["og ", 59, 1], ["fin ", 60, 2], ["na", 62, 1], ["tur", 64, 2]],
  [["Dyp", 55, 1], ["ere ", 52, 1], ["enn ", 55, 1], ["før", 57, 2, "golden"], ["nå ", 59, 2]],
  [["A", 59, 2], ["men ", 55, 2], ["a", 57, 1], ["men", 52, 4]],
];

/** Duett: to stemmer som synger vekselvis og til slutt sammen. */
export const DEMO_DUET: SongView = (() => {
  const a = sequence(2500, 4, DUET_A);
  // Stemme 2 starter midt i pausen til stemme 1, og de to siste linjene overlapper.
  const b = sequence(2500 + 7 * BEAT_MS, 4, DUET_B);
  const end = Math.max(a[a.length - 1]!.endMs, b[b.length - 1]!.endMs);
  return {
    id: "dev-duett",
    title: "Vekselsang",
    artist: "Utviklingsduett",
    durationMs: end + 2500,
    theme: "kirkeglass",
    tracks: [a, b],
  };
})();

const PALETTE = ["#3b82f6", "#e11d48", "#10b981", "#f59e0b"] as const;
const NAMES = ["Ola", "Kari", "Pastor Pål", "Tante Berit"] as const;
const AVATARS = ["orgel", "due", "klokke", "pipe"] as const;

export function demoPlayer(i: number, connected = true): Player {
  return {
    id: `p${i + 1}`,
    name: NAMES[i % 4]!,
    color: PALETTE[i % 4]!,
    avatar: AVATARS[i % 4]!,
    source: { kind: "phone" },
    latencyMs: 0,
    connected,
  };
}

export type ScenarioId = "solo" | "duet" | "four" | "duet4";

export interface Scenario {
  id: ScenarioId;
  label: string;
  song: SongView;
  lanes: Lane[];
  /** Treffsikkerhet per bane (0–1), brukt av den falske sangeren. */
  accuracy: number[];
}

const lanes = (tracks: number[]): Lane[] => tracks.map((trackIndex, i) => ({ player: demoPlayer(i), trackIndex }));

export const SCENARIOS: Record<ScenarioId, Scenario> = {
  solo: { id: "solo", label: "Solo", song: DEMO_SOLO, lanes: lanes([0]), accuracy: [0.85] },
  duet: { id: "duet", label: "Duett (2)", song: DEMO_DUET, lanes: lanes([0, 1]), accuracy: [0.9, 0.7] },
  four: { id: "four", label: "4 spillere", song: DEMO_SOLO, lanes: lanes([0, 0, 0, 0]), accuracy: [0.95, 0.8, 0.6, 0.35] },
  duet4: { id: "duet4", label: "Duett (4)", song: DEMO_DUET, lanes: lanes([0, 1, 0, 1]), accuracy: [0.95, 0.8, 0.6, 0.35] },
};

export const SCENARIO_IDS = Object.keys(SCENARIOS) as ScenarioId[];
