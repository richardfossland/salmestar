import { describe, expect, it } from "vitest";
import { OffsetClock, SongClock, TimeMapper, type ClockSample, type ClockSource } from "./clock";

/** Falsk lydkontekst: lydtid går i trinn à `step` s, med utgangsforsinkelse `latency` s. */
class FakeSource implements ClockSource {
  perfMs = 1000;
  constructor(
    private readonly latency = 0.04,
    private readonly step = 128 / 48000,
    private readonly perfSkew = 0,
  ) {}
  nowMs(): number {
    return this.perfMs;
  }
  advance(ms: number): void {
    this.perfMs += ms;
  }
  sample(): ClockSample {
    const trueSec = (this.perfMs / 1000) * (1 + this.perfSkew);
    const renderSec = Math.floor(trueSec / this.step) * this.step; // currentTime går i trinn
    return { perfMs: this.perfMs, renderSec, heardSec: renderSec - this.latency };
  }
}

describe("TimeMapper", () => {
  it("følger en jevn forskjell og regner begge veier", () => {
    const m = new TimeMapper();
    m.observe(5000, 4.0);
    expect(m.audioAt(5500)).toBeCloseTo(4.5, 6);
    expect(m.perfAt(4.5)).toBeCloseTo(5500, 6);
  });

  it("glatter små svingninger og hopper ved store avvik", () => {
    const m = new TimeMapper(0.1, 0.1);
    m.observe(0, 0);
    m.observe(1000, 1.004); // 4 ms avvik: glattes
    expect(Math.abs(m.audioAt(1000) - 1.0)).toBeLessThan(0.001);
    m.observe(2000, 2.5); // 0,5 s avvik: hopper
    expect(m.audioAt(2000)).toBeCloseTo(2.5, 6);
  });

  it("kaster før første observasjon", () => {
    expect(() => new TimeMapper().audioAt(0)).toThrow();
  });
});

describe("SongClock", () => {
  function setup() {
    const src = new FakeSource();
    const clock = new SongClock(src);
    clock.poll();
    return { src, clock };
  }

  it("står stille før start og etter pause", () => {
    const { src, clock } = setup();
    expect(clock.songMs()).toBe(0);
    clock.start(src.sample().renderSec, 0);
    src.advance(500);
    clock.poll();
    clock.pause();
    const frozen = clock.songMs();
    src.advance(500);
    clock.poll();
    expect(clock.songMs()).toBe(frozen);
  });

  it("er kontinuerlig og aldri bakover, selv når lydtid går i trinn", () => {
    const { src, clock } = setup();
    const when = src.sample().renderSec + 0.15;
    clock.start(when, 0);
    let prev = -Infinity;
    let maxJump = 0;
    for (let i = 0; i < 600; i++) {
      src.advance(16.7);
      clock.poll();
      const t = clock.songMs();
      expect(t).toBeGreaterThanOrEqual(prev);
      if (prev > -Infinity) maxJump = Math.max(maxJump, t - prev);
      prev = t;
    }
    // 600 rammer à 16,7 ms; ingen ramme skal hoppe mer enn ~én blokk (2,7 ms) fra 16,7 ms
    expect(maxJump).toBeLessThan(16.7 + 3.5);
  });

  it("holder tritt med lydtid (avvik under 3 ms etter ti sekunder)", () => {
    const { src, clock } = setup();
    const when = src.sample().renderSec;
    clock.start(when, 2000);
    for (let i = 0; i < 600; i++) {
      src.advance(16.7);
      clock.poll();
    }
    const heardNow = src.sample().heardSec;
    const expected = 2000 + (heardNow - when) * 1000;
    expect(Math.abs(clock.songMs() - expected)).toBeLessThan(3);
  });

  it("måler utgangsforsinkelsen", () => {
    const { src, clock } = setup();
    for (let i = 0; i < 100; i++) {
      src.advance(16.7);
      clock.poll();
    }
    expect(clock.latencySec).toBeCloseTo(0.04, 3);
  });

  it("songMsAtRender trekker fra utgangsforsinkelse og inngangsforsinkelse", () => {
    const src = new FakeSource(0.04);
    const clock = new SongClock(src, { inputLatencySec: 0.01 });
    clock.poll();
    clock.start(10, 0); // heard-tid 10 s = sangtid 0
    // Render-tid 10,05 ⇒ heard 10,01 ⇒ minus inngang 10,00 ⇒ 0 ms
    expect(clock.songMsAtRender(10.05)).toBeCloseTo(0, 6);
    expect(clock.songMsAtRender(10.15)).toBeCloseTo(100, 6);
  });

  it("seek (ny start) tillates å gå bakover", () => {
    const { src, clock } = setup();
    clock.start(src.sample().renderSec, 5000);
    src.advance(1000);
    clock.poll();
    expect(clock.songMs()).toBeGreaterThan(5900);
    clock.start(src.sample().renderSec, 1000);
    clock.poll();
    expect(clock.songMs()).toBeLessThan(1100);
  });
});

describe("OffsetClock (mobil)", () => {
  it("regner sangtid fra render-tid og klokkeavvik", () => {
    const src = new FakeSource(0, 128 / 48000);
    const clock = new OffsetClock(src);
    expect(clock.synced).toBe(false);
    for (let i = 0; i < 50; i++) {
      src.advance(20);
      clock.poll();
    }
    // Verten ligger 7000 ms foran vår performance.now().
    clock.setOffset(7000);
    expect(clock.synced).toBe(true);
    const s = src.sample();
    // Lyd fanget ved render-tid s.renderSec ≈ perf s.perfMs (innenfor ett trinn) ⇒ sangtid ≈ perf + 7000
    expect(Math.abs(clock.songMsAtRender(s.renderSec) - (s.perfMs + 7000))).toBeLessThan(3);
  });

  it("kaster uten synk", () => {
    const clock = new OffsetClock(new FakeSource());
    clock.poll();
    expect(() => clock.songMsAtRender(1)).toThrow();
  });
});
