// Web-runden (W1): lyd og klokke med Web Audio, tonehøyde fra mikrofonen i en AudioWorklet
// (pitch-wasm), og poeng fra salmestar-wasm via `webFeed`. Skjermen får de samme `HostEvent`-ene
// som fra Tauri. Se «Web-app først» i docs/PLAN.md.
import {
  AudioContextSource,
  PitchNode,
  compilePitchWasm,
  SongClock,
  SongPlayer,
  loadAudio,
  openMic,
  type Mic,
} from "@salmestar/audio-web";
import type { PitchFrame } from "@salmestar/protocol";
import init, { WasmSession, fakeFramesJson } from "../../../../crates/salmestar-wasm/pkg/salmestar_wasm.js";
import scoringWasmUrl from "../../../../crates/salmestar-wasm/pkg/salmestar_wasm_bg.wasm?url";
import pitchWasmUrl from "../../../../crates/pitch-wasm/pkg/pitch_wasm_bg.wasm?url";
import workletUrl from "../../../../crates/pitch-wasm/pkg/pitch-worklet.js?url";
import type { StartRequest } from "../api";
import { createWebFeed, type GameFeed } from "../feed";
import { createFramePump, DEFAULT_MIC, micDevices, roundConfigJson } from "./roundSetup";
import type { WebSong } from "./songs";

export interface WebRound {
  feed: GameFeed;
  /** Stopper lyd, mikrofoner og motor. Trygg å kalle flere ganger. */
  stop(): void;
}

let wasmReady: Promise<unknown> | null = null;
const loadScoring = () => (wasmReady ??= init({ module_or_path: scoringWasmUrl }));

/**
 * Gjør alt klart til en runde. `ctx` må være laget i en brukerhandling (klikket på «Syng!»),
 * ellers lar ikke Safari den spille. Lyden starter først når skjermen begynner å lytte på feeden.
 */
export async function startWebRound(ctx: AudioContext, req: StartRequest, song: WebSong): Promise<WebRound> {
  const cleanups: (() => void)[] = [];
  const stopAll = () => {
    while (cleanups.length) {
      try {
        cleanups.pop()!();
      } catch {
        /* rydd videre */
      }
    }
  };

  cleanups.push(() => void ctx.close());
  try {
    const [buffer] = await Promise.all([loadAudio(ctx, song.audioUrl), loadScoring()]);

    // Mikrofoner først: klokka trenger inngangsforsinkelsen de oppgir.
    const mics = new Map<string, Mic>();
    for (const id of micDevices(req)) {
      const mic = await openMic(ctx, id === DEFAULT_MIC ? undefined : id);
      cleanups.push(() => mic.stop());
      mics.set(id, mic);
    }
    const inputLatencySec = Math.max(0, ...[...mics.values()].map((m) => m.inputLatencySec));
    const clock = new SongClock(new AudioContextSource(ctx), { inputLatencySec });
    const player = new SongPlayer(ctx, clock, buffer);
    cleanups.push(() => player.stop());
    let ended = false;
    player.onEnded = () => (ended = true);

    const listeners = new Set<(frames: readonly PitchFrame[]) => void>();
    const emit = (frames: readonly PitchFrame[]) => {
      if (frames.length) for (const l of listeners) l(frames);
    };

    // Én tonehøydenode per mikrofonspiller (flere kan dele samme mikrofon).
    const singsIntoMic = req.players.some((p) => p.input.kind === "host");
    const pitchModule = singsIntoMic ? await compilePitchWasm(pitchWasmUrl) : undefined;
    for (const p of req.players) {
      if (p.input.kind !== "host") continue;
      const mic = mics.get(p.input.deviceId)!;
      const node = await PitchNode.create(ctx, { workletUrl, wasmUrl: pitchWasmUrl }, pitchModule);
      cleanups.push(() => node.close());
      node.connectFrom(mic.source);
      node.attach(p.id, clock, (f) => emit([f]));
    }

    // Falske sangere: frames regnes ut på forhånd og slippes i takt med klokka.
    const pumps = req.players.flatMap((p, i) =>
      p.input.kind === "fake"
        ? [createFramePump(JSON.parse(fakeFramesJson(song.txt, p.trackIndex, p.id, p.input.accuracy, 0, i + 1)) as PitchFrame[])]
        : [],
    );

    const config = roundConfigJson(req);
    const inner = createWebFeed({
      createEngine: () => new WasmSession(song.txt, song.metaJson, config),
      frames: {
        subscribe(cb) {
          listeners.add(cb);
          return () => listeners.delete(cb);
        },
      },
      clock: {
        songMs() {
          clock.poll();
          const t = clock.songMs();
          for (const pump of pumps) emit(pump.due(t));
          return t;
        },
        hasEnded: () => ended,
      },
    });

    let started = false;
    const feed: GameFeed = {
      kind: "web",
      subscribe(handler) {
        const off = inner.subscribe(handler);
        if (!started) {
          started = true;
          void player.play();
        }
        return off;
      },
    };
    return { feed, stop: stopAll };
  } catch (e) {
    stopAll();
    throw e;
  }
}
