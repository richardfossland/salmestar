import type { PitchFrame } from "@salmestar/protocol";
import { stampFrame, type RawPitch, type RenderToSong } from "./stamp";

export interface PitchNodeUrls {
  /** `crates/pitch-wasm/pkg/pitch-worklet.js` (prelude + glue + prosessor i én fil). */
  workletUrl: string;
  /** `crates/pitch-wasm/pkg/pitch_wasm_bg.wasm`. */
  wasmUrl: string;
}

/** Henter WASM-bytes. */
export async function fetchPitchWasm(wasmUrl: string): Promise<ArrayBuffer> {
  const res = await fetch(wasmUrl);
  if (!res.ok) throw new Error(`Kunne ikke laste ${wasmUrl}: ${res.status}`);
  return await res.arrayBuffer();
}

/** Kompilerer WASM-modulen på hovedtråden (kan deles mellom flere noder). */
export async function compilePitchWasm(wasmUrl: string): Promise<WebAssembly.Module> {
  // `compile` av bytes fungerer overalt (compileStreaming krever riktig MIME-type og finnes ikke i alle).
  return await WebAssembly.compile(await fetchPitchWasm(wasmUrl));
}

/**
 * AudioWorkletNode som kjører `PitchStream` (WASM) og gir `PitchFrame`-er stemplet med sangtid.
 * Modulen sendes ferdig kompilert til workleten, som instansierer den synkront (AudioWorklet har
 * verken `fetch` eller `import` av wasm i alle nettlesere).
 */
export class PitchNode {
  private constructor(
    readonly node: AudioWorkletNode,
    private readonly sink: GainNode,
  ) {}

  /** Kalles for hver rå måling (før stempling). */
  onRaw: ((raw: RawPitch) => void) | null = null;

  /**
   * Prøver først å sende ferdig kompilert `WebAssembly.Module` til workleten, og om nettleseren ikke
   * kan klone den dit (eller workleten feiler), sendes rå bytes som kompileres i workleten.
   * `mode` i resultatet sier hva som virket.
   */
  static async create(ctx: AudioContext, urls: PitchNodeUrls, module?: WebAssembly.Module): Promise<PitchNode> {
    await ctx.audioWorklet.addModule(urls.workletUrl);
    const bytes = await fetchPitchWasm(urls.wasmUrl);
    const mod = module ?? (await WebAssembly.compile(bytes));
    let lastError: unknown;
    for (const mode of ["module", "bytes"] as const) {
      try {
        return await PitchNode.start(ctx, mode === "module" ? { module: mod } : { bytes }, mode);
      } catch (e) {
        lastError = e;
      }
    }
    throw lastError;
  }

  /** Hvordan WASM kom til workleten: `module` (ferdig kompilert) eller `bytes` (reserve). */
  mode: "module" | "bytes" = "module";

  private static async start(
    ctx: AudioContext,
    processorOptions: { module: WebAssembly.Module } | { bytes: ArrayBuffer },
    mode: "module" | "bytes",
  ): Promise<PitchNode> {
    const node = new AudioWorkletNode(ctx, "salmestar-pitch", {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [1],
      processorOptions,
    });
    // Noen nettlesere kjører bare noder som er koblet til utgangen. Null forsterkning, så ingenting høres.
    const sink = ctx.createGain();
    sink.gain.value = 0;
    node.connect(sink).connect(ctx.destination);
    const self = new PitchNode(node, sink);
    self.mode = mode;
    try {
      await new Promise<void>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("Workleten svarte ikke")), 3000);
        node.port.onmessage = (e: MessageEvent) => {
          if (e.data?.type === "ready") {
            clearTimeout(timer);
            node.port.onmessage = (ev: MessageEvent) => self.handle(ev.data);
            resolve();
          }
        };
        node.onprocessorerror = () => {
          clearTimeout(timer);
          reject(new Error("Tonehøyde-workleten feilet"));
        };
      });
    } catch (e) {
      self.close();
      throw e;
    }
    return self;
  }

  /** Stempler hver måling med sangtid og kaller `cb` med en `PitchFrame`. */
  attach(playerId: string, clock: RenderToSong, cb: (f: PitchFrame) => void): void {
    this.frameCb = (raw) => cb(stampFrame(raw, playerId, clock));
  }

  connectFrom(source: AudioNode): void {
    source.connect(this.node);
  }

  reset(): void {
    this.node.port.postMessage("reset");
  }

  close(): void {
    this.node.disconnect();
    this.sink.disconnect();
    this.node.port.onmessage = null;
  }

  private frameCb: ((raw: RawPitch) => void) | null = null;

  private handle(d: { type?: string } & RawPitch): void {
    if (d.type !== "frame") return;
    this.onRaw?.(d);
    this.frameCb?.(d);
  }
}
