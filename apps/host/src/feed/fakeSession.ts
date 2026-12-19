// Spiller av en `SongView` og lager `Pitch`/`Score`/`LineRated`/`Finished` som om Rust gjorde det.
// Ren logikk uten klokke og I/O: kall `advance(songMs)` med økende tid. Poengene her er KUN
// til utvikling av skjermen (forenklet); de ekte reglene ligger i crates/salmestar-core.
import type { HostEvent, LineRating, NoteView } from "@salmestar/protocol";
import titles from "../../../../content/titles.nb.json";
import { FRAME_MS } from "../game/state";
import { scores, singerFrame } from "./fakeSinger";
import { strSeed } from "./rng";
import type { Scenario } from "./demoSongs";

interface NoteStat {
  hit: number;
  frames: number;
}

interface LaneRun {
  playerId: string;
  trackIndex: number;
  accuracy: number;
  seed: number;
  hitWeight: number;
  totalWeight: number;
  combo: number;
  lastScore: number;
  lastCombo: number;
  nextNote: number;
  nextLine: number;
  notes: NoteView[];
  stats: Map<NoteView, NoteStat>;
}

const weight = (n: NoteView): number => (n.kind === "golden" || n.kind === "goldenRap" ? 2 : 1);

export function ratingFor(ratio: number): LineRating {
  if (ratio >= 0.92) return "perfect";
  if (ratio >= 0.75) return "great";
  if (ratio >= 0.5) return "good";
  if (ratio >= 0.2) return "ok";
  return "poor";
}

export function titleFor(score: number): string {
  let title = titles.titles[0]!.title;
  for (const t of titles.titles) if (score >= t.min) title = t.title;
  return title;
}

export class FakeSession {
  private readonly runs: LaneRun[];
  private frameT = 0;
  private finished = false;

  constructor(private readonly scenario: Scenario) {
    this.runs = scenario.lanes.map((lane, i) => {
      const notes = scenario.song.tracks[lane.trackIndex]!.flatMap((l) => l.notes);
      const totalWeight = notes.filter(scores).reduce((s, n) => s + (n.endMs - n.startMs) * weight(n), 0);
      return {
        playerId: lane.player.id,
        trackIndex: lane.trackIndex,
        accuracy: scenario.accuracy[i] ?? 0.7,
        seed: strSeed(lane.player.id),
        hitWeight: 0,
        totalWeight,
        combo: 0,
        lastScore: 0,
        lastCombo: 0,
        nextNote: 0,
        nextLine: 0,
        notes,
        stats: new Map(),
      };
    });
  }

  get done(): boolean {
    return this.finished;
  }

  start(): HostEvent[] {
    return [{ type: "songLoaded", song: this.scenario.song, lanes: this.scenario.lanes }];
  }

  private scoreOf(r: LaneRun): number {
    return r.totalWeight > 0 ? Math.round((10_000 * r.hitWeight) / r.totalWeight) : 0;
  }

  advance(toMs: number): HostEvent[] {
    if (this.finished) return [];
    const out: HostEvent[] = [];
    const song = this.scenario.song;
    const upTo = Math.min(toMs, song.durationMs);

    for (; this.frameT <= upTo; this.frameT += FRAME_MS) {
      for (const r of this.runs) {
        const lines = song.tracks[r.trackIndex]!;
        const f = singerFrame(lines, this.frameT, r.accuracy, r.seed);
        out.push({ type: "pitch", playerId: r.playerId, songMs: this.frameT, midi: f.midi, hit: f.hit });
        if (f.note && scores(f.note)) {
          const st = r.stats.get(f.note) ?? { hit: 0, frames: 0 };
          st.frames++;
          if (f.hit) {
            st.hit++;
            r.hitWeight += FRAME_MS * weight(f.note);
          }
          r.stats.set(f.note, st);
        }
      }
    }

    for (const r of this.runs) {
      const lines = song.tracks[r.trackIndex]!;
      // Combo: en note teller som truffet når over 60 % av rammene traff.
      while (r.nextNote < r.notes.length && r.notes[r.nextNote]!.endMs <= upTo) {
        const n = r.notes[r.nextNote++]!;
        if (!scores(n)) continue;
        const st = r.stats.get(n);
        if (st && st.frames > 0 && st.hit / st.frames >= 0.6) r.combo++;
        else r.combo = 0;
      }
      while (r.nextLine < lines.length && lines[r.nextLine]!.endMs <= upTo) {
        const line = lines[r.nextLine]!;
        let hit = 0;
        let frames = 0;
        for (const n of line.notes) {
          const st = r.stats.get(n);
          if (st) {
            hit += st.hit;
            frames += st.frames;
          }
        }
        const ratio = frames > 0 ? hit / frames : 0;
        out.push({ type: "lineRated", playerId: r.playerId, lineIndex: r.nextLine, rating: ratingFor(ratio) });
        r.nextLine++;
      }
      const score = this.scoreOf(r);
      if (score !== r.lastScore || r.combo !== r.lastCombo) {
        out.push({ type: "score", playerId: r.playerId, score, combo: r.combo });
        r.lastScore = score;
        r.lastCombo = r.combo;
      }
    }

    out.push({ type: "tick", songMs: upTo });

    if (toMs >= song.durationMs) {
      this.finished = true;
      out.push({
        type: "finished",
        results: this.runs.map((r) => {
          const score = this.scoreOf(r);
          return { playerId: r.playerId, score, title: titleFor(score) };
        }),
      });
    }
    return out;
  }
}
