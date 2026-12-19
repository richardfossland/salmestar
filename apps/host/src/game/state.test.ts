import { describe, expect, it } from "vitest";
import type { HostEvent, SongView } from "@salmestar/protocol";
import { line, note, player } from "./fixtures";
import { addHit, applyEvent, createGameState, KEEP_MS } from "./state";

const song: SongView = {
  id: "t",
  title: "Test",
  artist: "Ingen",
  durationMs: 10_000,
  theme: "x",
  tracks: [[line(note(0, 1000, 60))]],
};
const load = (): ReturnType<typeof createGameState> => {
  const s = createGameState();
  applyEvent(s, {
    type: "songLoaded",
    song,
    lanes: [
      { player: player("a"), trackIndex: 0 },
      { player: player("b"), trackIndex: 0 },
    ],
  });
  return s;
};

describe("addHit", () => {
  it("slår sammen tette rammer til ett spenn", () => {
    const spans: { start: number; end: number }[] = [];
    for (const t of [100, 120, 140, 160]) addHit(spans, t);
    expect(spans).toEqual([{ start: 90, end: 170 }]);
  });
  it("hull gir nytt spenn", () => {
    const spans: { start: number; end: number }[] = [];
    addHit(spans, 100);
    addHit(spans, 400);
    expect(spans).toHaveLength(2);
  });
});

describe("applyEvent", () => {
  it("songLoaded lager én spillertilstand per bane", () => {
    const s = load();
    expect(s.phase).toBe("playing");
    expect(s.players.map((p) => p.player.id)).toEqual(["a", "b"]);
    expect(s.songSerial).toBe(1);
  });
  it("pitch fyller tonekurve og treffspenn per spiller", () => {
    const s = load();
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 100, midi: 60, hit: true });
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 120, midi: 61, hit: false });
    applyEvent(s, { type: "pitch", playerId: "b", songMs: 100, midi: null, hit: false });
    expect(s.byId.get("a")!.trail).toHaveLength(2);
    expect(s.byId.get("a")!.hits).toHaveLength(1);
    expect(s.byId.get("b")!.hits).toHaveLength(0);
  });
  it("ukjent spiller ignoreres", () => {
    const s = load();
    applyEvent(s, { type: "pitch", playerId: "z", songMs: 0, midi: 60, hit: true });
    applyEvent(s, { type: "score", playerId: "z", score: 1, combo: 1 });
    expect(s.players.every((p) => p.trail.length === 0 && p.score === 0)).toBe(true);
  });
  it("score og lineRated lagres uten at skjermen regner noe", () => {
    const s = load();
    applyEvent(s, { type: "score", playerId: "a", score: 1234, combo: 5 });
    applyEvent(s, { type: "lineRated", playerId: "a", lineIndex: 0, rating: "great" }, 900);
    const a = s.byId.get("a")!;
    expect(a.score).toBe(1234);
    expect(a.combo).toBe(5);
    expect(a.ratings.get(0)).toBe("great");
    expect(a.popup).toEqual({ lineIndex: 0, rating: "great", atMs: 900 });
  });
  it("tick beskjærer gammel kurve", () => {
    const s = load();
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 100, midi: 60, hit: true });
    applyEvent(s, { type: "tick", songMs: 100 + KEEP_MS + 1000 });
    expect(s.byId.get("a")!.trail).toHaveLength(0);
    expect(s.byId.get("a")!.hits).toHaveLength(0);
  });
  it("søk bakover fjerner kurve som ligger i «fremtiden»", () => {
    const s = load();
    applyEvent(s, { type: "tick", songMs: 5000 });
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 4900, midi: 60, hit: true });
    applyEvent(s, { type: "tick", songMs: 1000 });
    expect(s.byId.get("a")!.trail).toHaveLength(0);
    expect(s.songMs).toBe(1000);
  });
  it("søk bakover oppdaget i Pitch (før første Tick) rydder kurve og treff", () => {
    const s = load();
    applyEvent(s, { type: "tick", songMs: 5000 });
    for (const t of [4900, 4920, 4940]) applyEvent(s, { type: "pitch", playerId: "a", songMs: t, midi: 60, hit: true });
    applyEvent(s, { type: "pitch", playerId: "b", songMs: 4940, midi: 60, hit: true });
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 1000, midi: 62, hit: true });
    const a = s.byId.get("a")!;
    expect(a.trail.map((p) => p.t)).toEqual([1000]);
    expect(a.hits).toHaveLength(1);
    expect(a.hits[0]!.start).toBeLessThan(1000);
    // Andre spillere ryddes også, siden søket gjelder hele sangen.
    expect(s.byId.get("b")!.trail).toHaveLength(0);
    // Kurver og spenn er sortert etter videre pitch.
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 1020, midi: 62, hit: true });
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 1600, midi: 62, hit: true });
    expect(a.trail.map((p) => p.t)).toEqual([1000, 1020, 1600]);
    for (let i = 1; i < a.hits.length; i++) expect(a.hits[i]!.start).toBeGreaterThanOrEqual(a.hits[i - 1]!.end);
  });
  it("lite bakoverhopp (jitter) tømmer ikke", () => {
    const s = load();
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 1000, midi: 60, hit: true });
    applyEvent(s, { type: "pitch", playerId: "a", songMs: 960, midi: 60, hit: true });
    expect(s.byId.get("a")!.trail).toHaveLength(2);
  });
  it("finished lagrer resultatene", () => {
    const s = load();
    const ev: HostEvent = { type: "finished", results: [{ playerId: "a", score: 9000, title: "Kantor" }] };
    applyEvent(s, ev);
    expect(s.phase).toBe("finished");
    expect(s.results).toHaveLength(1);
  });
  it("ny sang nullstiller poeng", () => {
    const s = load();
    applyEvent(s, { type: "score", playerId: "a", score: 500, combo: 2 });
    applyEvent(s, { type: "songLoaded", song, lanes: [{ player: player("a"), trackIndex: 0 }] });
    expect(s.players).toHaveLength(1);
    expect(s.players[0]!.score).toBe(0);
    expect(s.songSerial).toBe(2);
  });
});
