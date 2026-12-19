import { describe, expect, it } from "vitest";
import { line, note } from "./fixtures";
import type { PitchPoint } from "./state";
import { isHitPoint, trailSegments } from "./trail";

const p = (t: number, midi: number | null, hit = false): PitchPoint => ({ t, midi, hit });
const lines = [line(note(0, 1000, 60, "a"), note(1000, 2000, 62, "fri", "freestyle"), note(2000, 3000, 64, "b"))];

describe("trailSegments", () => {
  it("lager linjestykker mellom nabopunkter, fordelt på treff og bom", () => {
    const s = trailSegments([p(100, 60, true), p(120, 60, true), p(140, 61, false)], lines, 0);
    expect(s.hit).toEqual([100, 60, 120, 60]);
    expect(s.miss).toEqual([120, 60, 140, 61]);
  });
  it("ingen strek over hull eller stille", () => {
    const s = trailSegments([p(100, 60, true), p(300, 60, true), p(320, null), p(340, 60, true)], lines, 0);
    expect(s.hit).toEqual([]);
    expect(s.miss).toEqual([]);
  });
  it("aldri strek bakover i tid (usortert kurve etter søk)", () => {
    const s = trailSegments([p(5000, 60, true), p(4980, 60, true), p(500, 61, true), p(520, 61, true)], lines, 0);
    expect(s.hit).toEqual([500, 61, 520, 61]);
    expect(s.miss).toEqual([]);
  });
  it("lik tid gir ingen strek", () => {
    expect(trailSegments([p(100, 60), p(100, 61)], lines, 0).miss).toEqual([]);
  });
  it("treff-stil brukes ikke over frie noter", () => {
    const s = trailSegments([p(1100, 62, true), p(1120, 62, true), p(1140, 62, true)], lines, 0);
    expect(s.hit).toEqual([]);
    expect(s.miss).toHaveLength(8);
    expect(isHitPoint(lines, p(1500, 62, true))).toBe(false);
    expect(isHitPoint(lines, p(500, 60, true))).toBe(true);
    expect(isHitPoint(lines, p(500, 60, false))).toBe(false);
  });
  it("fromT hopper over usynlig del", () => {
    const s = trailSegments([p(100, 60, true), p(120, 60, true), p(5000, 60, true), p(5020, 60, true)], lines, 4000);
    expect(s.hit).toEqual([5000, 60, 5020, 60]);
  });
});
