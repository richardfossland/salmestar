// Felles test mot den byggede WASM-en. Hopper over (med melding) hvis `crates/salmestar-wasm/pkg`
// ikke er bygd: kjør `crates/salmestar-wasm/build.sh` først.
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import type { HostEvent, PitchFrame } from "@salmestar/protocol";
import { createWebFeed, type ScoringEngine } from "./webFeed";

const ROOT = resolve(__dirname, "../../../..");
const PKG = resolve(ROOT, "crates/salmestar-wasm/pkg");
const WASM = resolve(PKG, "salmestar_wasm_bg.wasm");
const built = existsSync(WASM);
if (!built) {
  console.warn(`[webFeed.wasm.test] HOPPER OVER: ${WASM} finnes ikke. Kjør crates/salmestar-wasm/build.sh.`);
}

interface Wasm {
  WasmSession: new (song: string, meta: string, config: string) => ScoringEngine;
  fakeFramesJson(song: string, part: number, player: string, accuracy: number, lateMs: number, seed: number): string;
  initSync(m: { module: BufferSource }): unknown;
}

const song = (id: string) => ({
  txt: readFileSync(resolve(ROOT, "songs-dev", id, "song.txt"), "utf8"),
  meta: readFileSync(resolve(ROOT, "songs-dev", id, "salmestar.json"), "utf8"),
});

const lane = (id: string, track: number) => ({
  player: {
    id,
    name: id,
    color: "#d4a017",
    avatar: "orgel",
    source: { kind: "host", device: "falsk-sanger", channel: 0 },
    latencyMs: 0,
    connected: true,
  },
  trackIndex: track,
});

async function load(): Promise<Wasm> {
  const mod = (await import(/* @vite-ignore */ resolve(PKG, "salmestar_wasm.js"))) as Wasm;
  mod.initSync({ module: readFileSync(WASM) });
  return mod;
}

/** Spiller en hel duett gjennom webFeed med en manuell klokke og gir sluttpoengene. */
async function playDuet(accuracies: [number, number], lateMs: number, seeds: [number, number]) {
  const w = await load();
  const { txt, meta } = song("duett-test");
  const lanes = [lane("p1", 0), lane("p2", 1)];
  const config = JSON.stringify({ lanes, difficulty: "medium", mode: "duel" });
  const all: PitchFrame[] = [0, 1]
    .flatMap((i) => JSON.parse(w.fakeFramesJson(txt, i, `p${i + 1}`, accuracies[i]!, lateMs, seeds[i]!)) as PitchFrame[])
    .sort((a, b) => a.t - b.t);

  let now = 0;
  let deliver: (f: readonly PitchFrame[]) => void = () => {};
  const feed = createWebFeed({
    createEngine: () => new w.WasmSession(txt, meta, config),
    frames: { subscribe: (cb) => ((deliver = cb), () => {}) },
    clock: { songMs: () => now },
    setInterval: () => () => {},
  });
  const events: HostEvent[] = [];
  feed.subscribe((e) => events.push(e));
  // Frames kommer i takt med klokka, som fra en mikrofon.
  let i = 0;
  while (!feed.finished) {
    now += 16;
    const batch: PitchFrame[] = [];
    while (i < all.length && all[i]!.t <= now) batch.push(all[i++]!);
    deliver(batch);
    feed.step();
    if (now > 10 * 60_000) throw new Error("sangen tok aldri slutt");
  }
  const fin = events.at(-1);
  if (fin?.type !== "finished") throw new Error("siste hendelse er ikke finished");
  return { events, scores: Object.fromEntries(fin.results.map((r) => [r.playerId, r.score])) };
}

// I CI skal WASM være bygd (`pnpm build:wasm`), så der feiler testen i stedet for å hoppe over.
describe.skipIf(!built && !process.env.CI)("webFeed med ekte WASM", () => {
  it("duetten med perfekte falske sangere gir 10 000 / 10 000", async () => {
    const { scores } = await playDuet([1, 1], 0, [1, 2]);
    expect(scores).toEqual({ p1: 10000, p2: 10000 });
  });

  it("gir samme poengsum som Rust (pinnet i crates/salmestar-wasm, pinned_imperfect_duet_score)", async () => {
    const { scores, events } = await playDuet([0.7, 0.4], 40, [3, 4]);
    expect(scores).toEqual({ p1: 8352, p2: 5019 });
    expect(events[0]?.type).toBe("songLoaded");
    expect(events.some((e) => e.type === "lineRated")).toBe(true);
    expect(events.some((e) => e.type === "pitch")).toBe(true);
  });
});
