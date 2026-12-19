import { describe, expect, it } from "vitest";
import type { LineRating } from "@salmestar/protocol";
import { uiText } from "./uiText";

describe("uiText", () => {
  it("har tekst for alle rangeringer", () => {
    const all: LineRating[] = ["poor", "ok", "good", "great", "perfect"];
    for (const r of all) expect(uiText.rating[r].length).toBeGreaterThan(0);
  });
  it("kombo setter inn tallet", () => {
    expect(uiText.kombo(12)).toContain("12");
    expect(uiText.kombo(12)).not.toContain("{n}");
  });
  it("resultat og ventetekst finnes", () => {
    expect(uiText.resultat).not.toBe("");
    expect(uiText.venterTekst).not.toBe("");
  });
});
