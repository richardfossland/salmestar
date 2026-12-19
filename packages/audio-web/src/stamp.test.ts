import { describe, expect, it } from "vitest";
import { stampFrame } from "./stamp";

const clock = { songMsAtRender: (s: number) => s * 1000 - 250 };

describe("stampFrame", () => {
  it("stempler med sangtid og beholder tonen", () => {
    const f = stampFrame({ midi: 69.2, hz: 441, clarity: 0.93, rms: 0.2, centerTime: 3 }, "p1", clock);
    expect(f).toEqual({ playerId: "p1", t: 2750, midi: 69.2, clarity: 0.93, rms: 0.2 });
  });

  it("gir midi null uten tone, og klemmer klarhet og volum til 0–1", () => {
    const f = stampFrame({ midi: null, hz: 0, clarity: 1.4, rms: -1, centerTime: 1 }, "p2", clock);
    expect(f.midi).toBeNull();
    expect(f.clarity).toBe(1);
    expect(f.rms).toBe(0);
  });

  it("behandler NaN som ingen tone", () => {
    const f = stampFrame({ midi: Number.NaN, hz: 0, clarity: Number.NaN, rms: 0.1, centerTime: 0 }, "p", clock);
    expect(f.midi).toBeNull();
    expect(f.clarity).toBe(0);
  });
});
