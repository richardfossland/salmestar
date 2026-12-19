import { describe, expect, it, vi } from "vitest";
import type { HostEvent } from "@salmestar/protocol";
import { SCENARIOS, SCENARIO_IDS } from "./demoSongs";
import { createFakeFeed } from "./fakeFeed";
import { FakeSession, ratingFor, titleFor } from "./fakeSession";
import { singerFrame } from "./fakeSinger";
import { applyEvent, createGameState } from "../game/state";

function runAll(id: keyof typeof SCENARIOS, stepMs = 16): HostEvent[] {
  const s = new FakeSession(SCENARIOS[id]);
  const out = s.start();
  for (let t = 0; !s.done; t += stepMs) out.push(...s.advance(t));
  return out;
}

describe("demosanger", () => {
  for (const id of SCENARIO_IDS) {
    it(`${id}: linjer og noter er sortert og ligger innenfor sangen`, () => {
      const { song } = SCENARIOS[id];
      for (const track of song.tracks) {
        let prev = -1;
        for (const l of track) {
          expect(l.startMs).toBeGreaterThanOrEqual(prev);
          prev = l.startMs;
          expect(l.notes[0]!.startMs).toBe(l.startMs);
          expect(l.notes[l.notes.length - 1]!.endMs).toBe(l.endMs);
          expect(l.endMs).toBeLessThan(song.durationMs);
        }
      }
    });
  }
  it("duetten har to stemmer, og solo én", () => {
    expect(SCENARIOS.duet.song.tracks).toHaveLength(2);
    expect(SCENARIOS.solo.song.tracks).toHaveLength(1);
    expect(SCENARIOS.four.lanes).toHaveLength(4);
    expect(SCENARIOS.duet4.lanes.map((l) => l.trackIndex)).toEqual([0, 1, 0, 1]);
  });
});

describe("falsk sanger", () => {
  const lines = SCENARIOS.solo.song.tracks[0]!;
  const frames = (acc: number) => {
    let hit = 0;
    let inNote = 0;
    for (let t = 0; t < SCENARIOS.solo.song.durationMs; t += 20) {
      const f = singerFrame(lines, t, acc, 123);
      if (f.note && f.note.kind !== "freestyle") {
        inNote++;
        if (f.hit) hit++;
      }
    }
    return hit / inNote;
  };
  it("høy treffsikkerhet treffer mer enn lav", () => {
    expect(frames(1)).toBeGreaterThan(0.8);
    expect(frames(0.1)).toBeLessThan(0.3);
  });
  it("er deterministisk", () => {
    expect(singerFrame(lines, 3333, 0.7, 5)).toEqual(singerFrame(lines, 3333, 0.7, 5));
  });
});

describe("FakeSession", () => {
  it("rangering og titler", () => {
    expect(ratingFor(1)).toBe("perfect");
    expect(ratingFor(0)).toBe("poor");
    expect(titleFor(0)).toBe("Kirkerotte");
    expect(titleFor(9700)).toBe("Erkeengel");
  });
  for (const id of SCENARIO_IDS) {
    it(`${id}: hendelsene er gyldige og gir riktig sluttilstand`, () => {
      const sc = SCENARIOS[id];
      const events = runAll(id);
      expect(events[0]!.type).toBe("songLoaded");
      expect(events[events.length - 1]!.type).toBe("finished");
      // Tikkene går fremover.
      const ticks = events.flatMap((e) => (e.type === "tick" ? [e.songMs] : []));
      for (let i = 1; i < ticks.length; i++) expect(ticks[i]!).toBeGreaterThanOrEqual(ticks[i - 1]!);
      // Poeng går bare opp, og hver linje får én rangering per spiller.
      const state = createGameState();
      const last = new Map<string, number>();
      for (const e of events) {
        applyEvent(state, e);
        if (e.type === "score") {
          expect(e.score).toBeGreaterThanOrEqual(last.get(e.playerId) ?? 0);
          expect(e.score).toBeLessThanOrEqual(10_000);
          last.set(e.playerId, e.score);
        }
      }
      for (const [i, p] of state.players.entries()) {
        expect(p.ratings.size).toBe(sc.song.tracks[p.trackIndex]!.length);
        // Beste sanger har mest poeng.
        if (i > 0 && sc.accuracy[i]! < sc.accuracy[i - 1]! - 0.2) expect(p.score).toBeLessThan(state.players[i - 1]!.score);
      }
      expect(state.phase).toBe("finished");
      expect(state.results).toHaveLength(sc.lanes.length);
    });
  }
});

describe("fakeFeed", () => {
  it("spiller av med egen klokke og kan avmeldes", () => {
    vi.useFakeTimers();
    let wall = 0;
    const feed = createFakeFeed({ scenario: "solo", now: () => wall, loop: false });
    const got: HostEvent[] = [];
    const stop = feed.subscribe((e) => got.push(e));
    expect(got[0]!.type).toBe("songLoaded");
    for (let i = 0; i < 120; i++) {
      wall += 16;
      vi.advanceTimersByTime(16);
    }
    const ticks = got.filter((e) => e.type === "tick");
    expect(ticks.length).toBeGreaterThan(100);
    expect(got.some((e) => e.type === "pitch")).toBe(true);
    stop();
    const n = got.length;
    vi.advanceTimersByTime(1000);
    expect(got).toHaveLength(n);
    vi.useRealTimers();
  });
  it("restart sender songLoaded på nytt", () => {
    vi.useFakeTimers();
    const feed = createFakeFeed({ now: () => 0 });
    const got: HostEvent[] = [];
    const stop = feed.subscribe((e) => got.push(e));
    feed.restart("duet");
    const loaded = got.filter((e) => e.type === "songLoaded");
    expect(loaded).toHaveLength(2);
    expect(feed.scenario).toBe("duet");
    stop();
    vi.useRealTimers();
  });
});
