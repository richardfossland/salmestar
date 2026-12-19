import { describe, expect, it } from "vitest";
import type { SongSummary } from "../../api";
import { buildRequest, defaultPlayer } from "./setup";

const solo: SongSummary = { dir: "/s/a", id: "a", title: "A", artist: "X", durationMs: 1000, parts: ["P1"] };
const duet: SongSummary = { ...solo, dir: "/s/d", id: "d", parts: ["P1", "P2"] };

describe("buildRequest", () => {
  it("setter stemme 0 på sanger med én stemme", () => {
    const r = buildRequest(solo, [defaultPlayer(0), defaultPlayer(1)], "medium", "duel");
    expect(r.players.map((p) => p.trackIndex)).toEqual([0, 0]);
  });

  it("beholder stemmevalg på duett, men ikke i allsang", () => {
    const ps = [defaultPlayer(0), defaultPlayer(1)];
    expect(buildRequest(duet, ps, "easy", "duel").players.map((p) => p.trackIndex)).toEqual([0, 1]);
    expect(buildRequest(duet, ps, "easy", "singAlong").players.map((p) => p.trackIndex)).toEqual([0, 0]);
  });

  it("gir vertsmikrofon 30 ms forsinkelse og falsk sanger 0", () => {
    const mic = { ...defaultPlayer(0), input: { kind: "host" as const, deviceId: "in:0", channel: 2 } };
    const r = buildRequest(solo, [mic, defaultPlayer(1)], "hard", "duel");
    expect(r.players.map((p) => p.latencyMs)).toEqual([30, 0]);
  });

  it("fyller inn navn når feltet er tomt", () => {
    const r = buildRequest(solo, [{ ...defaultPlayer(0), name: "  " }], "medium", "duel");
    expect(r.players[0]!.name).toBe("Spiller 1");
  });
});
