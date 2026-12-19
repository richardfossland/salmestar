import { describe, expect, it } from "vitest";
import { line, note } from "./fixtures";
import {
  midiToY,
  noteAt,
  noteHeight,
  nowX,
  overlap,
  timeToX,
  trackPitchRange,
  visibleNotes,
  visibleRange,
  xToTime,
  type Viewport,
} from "./timeline";

const vp: Viewport = { x: 100, width: 1000, nowFrac: 0.2, windowMs: 5000 };

describe("tid ↔ x", () => {
  it("«nå» havner på nå-streken", () => {
    expect(timeToX(7000, 7000, vp)).toBe(nowX(vp));
    expect(nowX(vp)).toBe(300);
  });
  it("én sekund frem er 200 px til høyre", () => {
    expect(timeToX(8000, 7000, vp)).toBe(500);
    expect(timeToX(6000, 7000, vp)).toBe(100);
  });
  it("xToTime er inversen", () => {
    for (const t of [0, 1234, 9999]) expect(xToTime(timeToX(t, 4000, vp), 4000, vp)).toBeCloseTo(t);
  });
  it("synlig tidsrom dekker hele bredden", () => {
    const [from, to] = visibleRange(10_000, vp);
    expect(from).toBe(9000);
    expect(to).toBe(14_000);
    expect(to - from).toBe(vp.windowMs);
  });
});

describe("tonehøyde", () => {
  const lines = [line(note(0, 500, 60), note(500, 1000, 67)), line(note(2000, 2500, 64))];
  it("rekkevidden får luft og minst 10 rader", () => {
    const r = trackPitchRange(lines);
    expect(r.min).toBeLessThanOrEqual(59);
    expect(r.max).toBeGreaterThanOrEqual(68);
    expect(r.max - r.min + 1).toBeGreaterThanOrEqual(10);
  });
  it("brede melodier utvides ikke unødig", () => {
    const wide = [line(note(0, 100, 40), note(100, 200, 80))];
    const r = trackPitchRange(wide, 1, 10);
    expect(r).toEqual({ min: 39, max: 81 });
  });
  it("tom stemme gir et brukbart område", () => {
    const r = trackPitchRange([]);
    expect(r.max - r.min + 1).toBe(10);
  });
  it("høyere tone gir mindre y, og alt ligger i banen", () => {
    const r = trackPitchRange(lines);
    const top = 200;
    const h = 160;
    const yLow = midiToY(r.min, r, top, h);
    const yHigh = midiToY(r.max, r, top, h);
    expect(yHigh).toBeLessThan(yLow);
    expect(yHigh).toBeGreaterThan(top);
    expect(yLow).toBeLessThan(top + h);
  });
  it("notehøyden holdes innenfor 8–30 px", () => {
    expect(noteHeight({ min: 0, max: 200 }, 100)).toBe(8);
    expect(noteHeight({ min: 0, max: 2 }, 1000)).toBe(30);
  });
});

describe("synlige noter", () => {
  const lines = [
    line(note(0, 1000, 60, "a")),
    line(note(2000, 3000, 62, "b"), note(3000, 4000, 64, "c")),
    line(note(8000, 9000, 65, "d")),
  ];
  it("tar bare noter som overlapper vinduet", () => {
    expect(visibleNotes(lines, 2500, 3500).map((n) => n.text)).toEqual(["b", "c"]);
    expect(visibleNotes(lines, 4500, 7000)).toEqual([]);
    expect(visibleNotes(lines, 0, 100_000)).toHaveLength(4);
  });
  it("tar med en note som akkurat stikker inn i vinduet", () => {
    expect(visibleNotes(lines, 900, 1500).map((n) => n.text)).toEqual(["a"]);
  });
  it("noteAt finner noten som synges", () => {
    expect(noteAt(lines, 3500)?.text).toBe("c");
    expect(noteAt(lines, 1500)).toBeNull();
    expect(noteAt(lines, 3000)?.text).toBe("c");
  });
  it("overlapp", () => {
    expect(overlap(0, 10, 5, 20)).toEqual([5, 10]);
    expect(overlap(0, 10, 10, 20)).toBeNull();
  });
});
