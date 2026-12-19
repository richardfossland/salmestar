import type { PitchFrame } from "@salmestar/protocol";
import { describe, expect, it } from "vitest";
import type { StartRequest } from "../api";
import { startErrorText } from "./backend";
import { buildLanes, createFramePump, micDevices, roundConfigJson } from "./roundSetup";
import { buildSongs, parseHeader, webSongs } from "./songs";

const req: StartRequest = {
  songDir: "duett-test",
  difficulty: "medium",
  mode: "duel",
  players: [
    { id: "a", name: "Ada", color: "#d4a017", avatar: "orgel", trackIndex: 0, latencyMs: 0, input: { kind: "host", deviceId: "default", channel: 1 } },
    { id: "b", name: "Bo", color: "#2563eb", avatar: "due", trackIndex: 1, latencyMs: 0, input: { kind: "fake", accuracy: 1, octaveShift: 0 } },
    { id: "c", name: "Cy", color: "#be123c", avatar: "due", trackIndex: 0, latencyMs: 0, input: { kind: "host", deviceId: "default", channel: 1 } },
  ],
};

describe("web-sanger", () => {
  it("finner de tre testsangene i songs-dev, med duetten som duett", () => {
    const songs = webSongs();
    expect(songs.map((s) => s.summary.id).sort()).toEqual(["blandet-test", "duett-test", "skala-test"]);
    const duet = songs.find((s) => s.summary.id === "duett-test")!;
    expect(duet.summary.title).toBe("Duetten");
    expect(duet.summary.parts).toEqual(["Første", "Andre"]);
    expect(duet.audioUrl).toMatch(/audio\.wav/);
    expect(songs.find((s) => s.summary.id === "skala-test")!.summary.parts).toEqual([""]);
  });

  it("hopper over sanger uten lydfil eller salmestar.json", () => {
    const txt = "#TITLE:X\n#MP3:a.mp3\n: 0 1 60 la\nE";
    expect(buildSongs({ "/s/x/song.txt": txt }, {}, { "/s/x/a.mp3": "u" })).toEqual([]);
    expect(buildSongs({ "/s/x/song.txt": txt }, { "/s/x/salmestar.json": "{}" }, {})).toEqual([]);
    expect(buildSongs({ "/s/x/song.txt": txt }, { "/s/x/salmestar.json": "{}" }, { "/s/x/a.mp3": "u" })[0]!.summary.id).toBe("x");
  });

  it("leser UltraStar-hodet", () => {
    const h = parseHeader("#TITLE: Deilig er jorden \r\n#ARTIST:B. S. Ingemann\n: 0 1 60 x");
    expect(h.get("TITLE")).toBe("Deilig er jorden");
    expect(h.get("ARTIST")).toBe("B. S. Ingemann");
  });
});

describe("web-runde", () => {
  it("lager baner som Tauri, med falsk sanger merket som egen enhet", () => {
    const lanes = buildLanes(req);
    expect(lanes.map((l) => [l.player.id, l.trackIndex])).toEqual([["a", 0], ["b", 1], ["c", 0]]);
    expect(lanes[1]!.player.source).toEqual({ kind: "host", device: "falsk-sanger", channel: 0 });
    expect(JSON.parse(roundConfigJson(req))).toMatchObject({ difficulty: "medium", mode: "duel" });
  });

  it("åpner hver mikrofon én gang selv om flere spillere deler den", () => {
    expect(micDevices(req)).toEqual(["default"]);
  });

  it("slipper falske frames i takt med klokka, hver bare én gang", () => {
    const f = (t: number): PitchFrame => ({ playerId: "b", t, midi: 60, clarity: 1, rms: 0.2 });
    const pump = createFramePump([f(30), f(10), f(20)]);
    expect(pump.due(5)).toEqual([]);
    expect(pump.due(20).map((x) => x.t)).toEqual([10, 20]);
    expect(pump.due(20)).toEqual([]);
    expect(pump.due(1000).map((x) => x.t)).toEqual([30]);
  });
});

describe("feilmeldinger", () => {
  it("gir norsk tekst når mikrofonen nektes eller mangler", () => {
    expect(startErrorText(new DOMException("Permission denied", "NotAllowedError"))).toMatch(/tillatelse/);
    expect(startErrorText(new DOMException("x", "NotFoundError"))).toMatch(/Fant ingen mikrofon/);
    expect(startErrorText(new Error("boom"))).toMatch(/boom/);
  });
});

