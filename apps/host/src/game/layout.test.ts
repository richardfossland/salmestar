import { describe, expect, it } from "vitest";
import { computeLayout, type Rect } from "./layout";

const inside = (r: Rect, w: number, h: number) => r.x >= 0 && r.y >= 0 && r.x + r.w <= w && r.y + r.h <= h;
const disjointY = (a: Rect, b: Rect) => a.y + a.h <= b.y || b.y + b.h <= a.y;

describe("computeLayout", () => {
  for (const [w, h] of [
    [1920, 1080],
    [1280, 720],
    [960, 540],
  ] as const) {
    for (const n of [1, 2, 3, 4]) {
      for (const blocks of [1, 2]) {
        it(`${w}×${h}, ${n} baner, ${blocks} tekstblokker: alt ligger på skjermen uten overlapp`, () => {
          const L = computeLayout(w, h, n, blocks);
          expect(L.lanes).toHaveLength(n);
          expect(L.lyrics).toHaveLength(blocks);
          const rects = [L.header, ...L.lanes.flatMap((l) => [l.card, l.highway]), ...L.lyrics];
          for (const r of rects) expect(inside(r, w, h)).toBe(true);
          const rows = [L.header, ...L.lanes.map((l) => l.highway), ...L.lyrics];
          for (let i = 0; i < rows.length; i++) {
            for (let j = i + 1; j < rows.length; j++) expect(disjointY(rows[i]!, rows[j]!)).toBe(true);
          }
          for (const l of L.lanes) {
            expect(l.highway.w).toBeGreaterThan(l.highway.h);
            expect(l.card.x + l.card.w).toBeLessThanOrEqual(l.highway.x);
          }
        });
      }
    }
  }
  it("fire baner er like høye", () => {
    const L = computeLayout(1920, 1080, 4, 1);
    expect(new Set(L.lanes.map((l) => l.highway.h)).size).toBe(1);
  });
});
