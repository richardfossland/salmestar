import { describe, expect, it } from "vitest";
import type { HostEvent, PitchFrame } from "@salmestar/protocol";
import { createWebFeed, type FrameSource, type ScoringEngine } from "./webFeed";

const SONG_LOADED = { type: "songLoaded", song: { id: "x", durationMs: 1000, tracks: [[]] }, lanes: [] };

function fakeEngine() {
  const calls: string[] = [];
  const received: PitchFrame[] = [];
  const engine: ScoringEngine = {
    songLoadedJson: () => JSON.stringify(SONG_LOADED),
    pushFrames: (j) => received.push(...(JSON.parse(j) as PitchFrame[])),
    tick: (ms) => {
      calls.push(`tick ${ms}`);
      return JSON.stringify([{ type: "score", playerId: "p1", score: 1, combo: 0 }]);
    },
    finish: () => {
      calls.push("finish");
      return JSON.stringify([{ type: "finished", results: [] }]);
    },
    setLatency: (p, ms) => calls.push(`latency ${p} ${ms}`),
    free: () => calls.push("free"),
  };
  return { engine, calls, received };
}

function setup(graceMs = 0) {
  const e = fakeEngine();
  let push: (f: readonly PitchFrame[]) => void = () => {};
  let unsubscribed = false;
  const frames: FrameSource = {
    subscribe(cb) {
      push = cb;
      return () => (unsubscribed = true);
    },
  };
  let now = 0;
  let timerStopped = false;
  const feed = createWebFeed({
    createEngine: () => e.engine,
    frames,
    clock: { songMs: () => now },
    tickMs: 100,
    graceMs,
    setInterval: () => () => (timerStopped = true),
  });
  const got: HostEvent[] = [];
  return {
    feed,
    got,
    e,
    push: (f: PitchFrame[]) => push(f),
    setNow: (n: number) => (now = n),
    state: () => ({ unsubscribed, timerStopped }),
  };
}

describe("webFeed", () => {
  it("sender songLoaded først, så tick og hendelser fra motoren", () => {
    const s = setup();
    s.feed.subscribe((ev) => s.got.push(ev));
    expect(s.got.map((x) => x.type)).toEqual(["songLoaded"]);
    s.setNow(100);
    s.feed.step();
    expect(s.got.map((x) => x.type)).toEqual(["songLoaded", "tick", "score"]);
    expect(s.e.calls).toEqual(["tick 100"]);
  });

  it("sender frames fra kilden videre til motoren som JSON", () => {
    const s = setup();
    s.feed.subscribe(() => {});
    const f: PitchFrame = { playerId: "p1", t: 5, midi: 60, clarity: 0.9, rms: 0.2 };
    s.push([f]);
    s.push([]);
    expect(s.e.received).toEqual([f]);
  });

  it("avslutter ved sangens slutt med Finished, og stopper tidtaker og kilde", () => {
    const s = setup();
    s.feed.subscribe((ev) => s.got.push(ev));
    s.setNow(1000);
    s.feed.step();
    expect(s.got.at(-1)?.type).toBe("finished");
    expect(s.feed.finished).toBe(true);
    expect(s.state()).toEqual({ unsubscribed: true, timerStopped: true });
    const n = s.got.length;
    s.feed.step();
    expect(s.got.length).toBe(n);
  });

  it("klokkas eget slutt-signal går foran sangens lengde", () => {
    const e = fakeEngine();
    let ended = false;
    const feed = createWebFeed({
      createEngine: () => e.engine,
      frames: { subscribe: () => () => {} },
      clock: { songMs: () => 10, hasEnded: () => ended },
      graceMs: 0,
      setInterval: () => () => {},
    });
    feed.subscribe(() => {});
    feed.step();
    expect(feed.finished).toBe(false);
    ended = true;
    feed.step();
    expect(feed.finished).toBe(true);
  });

  it("venter graceMs etter sangslutt, så sene mobilframes teller på siste note", () => {
    const s = setup(300);
    s.feed.subscribe((ev) => s.got.push(ev));
    s.setNow(1000);
    s.feed.step(); // slutt oppdaget, 0 ms
    s.feed.step(); // 100 ms
    const late: PitchFrame = { playerId: "p1", t: 990, midi: 60, clarity: 0.9, rms: 0.2 };
    s.push([late]); // kommer ~200 ms for sent
    s.feed.step(); // 200 ms
    expect(s.feed.finished).toBe(false);
    expect(s.e.received).toContainEqual(late);
    s.feed.step(); // 300 ms
    expect(s.feed.finished).toBe(true);
    expect(s.got.at(-1)?.type).toBe("finished");
  });

  it("senere lyttere får songLoaded, og siste avmelding frigjør motoren", () => {
    const s = setup();
    const a = s.feed.subscribe(() => {});
    const late: HostEvent[] = [];
    const b = s.feed.subscribe((ev) => late.push(ev));
    expect(late.map((x) => x.type)).toEqual(["songLoaded"]);
    a();
    expect(s.e.calls).not.toContain("free");
    b();
    expect(s.e.calls).toContain("free");
  });
});
