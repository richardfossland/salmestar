import { describe, expect, it } from "vitest";
import { mix, parseColor, readPalette } from "./theme";

describe("tema", () => {
  it("mix blander farger", () => {
    expect(mix(0x000000, 0xffffff, 0)).toBe(0x000000);
    expect(mix(0x000000, 0xffffff, 1)).toBe(0xffffff);
    expect(mix(0xff0000, 0x0000ff, 0.5)).toBe(0x800080);
  });
  it("parseColor", () => {
    expect(parseColor("#fff")).toBe(0xffffff);
    expect(parseColor(" #1d4ed8 ")).toBe(0x1d4ed8);
    expect(parseColor("blue")).toBeNull();
  });
  it("readPalette har reserveverdier uten DOM", () => {
    const p = readPalette(null);
    expect(p.gold).toBe(0xd4a017);
    expect(p.bg).toBe(0x0b0f1e);
  });
});
