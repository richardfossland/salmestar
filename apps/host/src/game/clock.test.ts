import { describe, expect, it } from "vitest";
import { MAX_EXTRAPOLATION_MS, SongClock } from "./clock";

describe("SongClock", () => {
  it("interpolerer mellom tikk", () => {
    const c = new SongClock();
    c.tick(1000, 0);
    expect(c.now(0)).toBe(1000);
    expect(c.now(8)).toBe(1008);
    c.tick(1016, 16);
    expect(c.now(24)).toBe(1024);
  });
  it("går aldri baklengs ved litt ujevne tikk", () => {
    const c = new SongClock();
    c.tick(1000, 0);
    expect(c.now(30)).toBe(1030);
    c.tick(1020, 30); // tikk som kom «for sent»
    expect(c.now(31)).toBeGreaterThanOrEqual(1030);
  });
  it("stopper å gjette når tikkene uteblir (pause)", () => {
    const c = new SongClock();
    c.tick(5000, 0);
    expect(c.now(10_000)).toBe(5000 + MAX_EXTRAPOLATION_MS);
  });
  it("pause: frosne tikk stopper gjettingen og viser nøyaktig songMs", () => {
    const c = new SongClock();
    c.tick(900, 0);
    c.tick(916, 16);
    expect(c.now(32)).toBeGreaterThan(916); // fortsatt i gang
    c.tick(1000, 50); // siste vanlige tikk før pause
    c.now(60);
    c.tick(1000, 150); // første frosne tikk
    expect(c.now(150)).toBe(1000);
    expect(c.now(200)).toBe(1000);
    c.tick(1000, 250);
    expect(c.now(1000)).toBe(1000);
  });
  it("fortsett etter pause: ingen 120 ms-hopp, klokka går videre fra riktig sted", () => {
    const c = new SongClock();
    c.tick(1000, 0);
    c.tick(1000, 100);
    expect(c.now(100)).toBe(1000);
    c.tick(1016, 116); // spillet fortsetter
    expect(c.now(116)).toBe(1016);
    expect(c.now(126)).toBe(1026);
  });
  it("snapper ved søk, både fremover og bakover", () => {
    const c = new SongClock();
    c.tick(5000, 0);
    c.now(0);
    c.tick(1000, 16);
    expect(c.now(16)).toBe(1000);
    c.tick(30_000, 32);
    expect(c.now(32)).toBe(30_000);
  });
});
