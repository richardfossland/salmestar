// Kjører den ekte workleten (pkg/pitch-worklet.js + .wasm) i Node med en etterlignet
// AudioWorkletGlobalScope, og mater den en generert sinus i blokker à 128 samples.
// Hoppes over hvis WASM ikke er bygget (`crates/pitch-wasm/build.sh`).
import { existsSync, readFileSync } from "node:fs";
import vm from "node:vm";
import { describe, expect, it } from "vitest";

const pkg = new URL("../../../crates/pitch-wasm/pkg/", import.meta.url);
const jsPath = new URL("pitch-worklet.js", pkg);
const wasmPath = new URL("pitch_wasm_bg.wasm", pkg);
const built = existsSync(jsPath) && existsSync(wasmPath);

interface Frame {
  type: string;
  midi: number | null;
  hz: number;
  clarity: number;
  rms: number;
  centerTime: number;
}

function runWorklet(sampleRate: number, signal: Float32Array, useBytes = false): Frame[] {
  const messages: Frame[] = [];
  let Processor!: new (o: unknown) => { process(i: Float32Array[][]): boolean; port: { postMessage(m: unknown): void } };
  const scope: Record<string, unknown> = {
    sampleRate,
    currentTime: 0,
    console,
    AudioWorkletProcessor: class {
      port = { postMessage: (m: Frame) => messages.push(m), onmessage: null };
    },
    registerProcessor: (_: string, p: typeof Processor) => (Processor = p),
  };
  scope.globalThis = scope;
  const ctx = vm.createContext(scope);
  vm.runInContext(readFileSync(jsPath, "utf8"), ctx);
  // Modulen må komme fra samme sfære (realm) som workletens WebAssembly.
  const ctxWasm = vm.runInContext("WebAssembly", ctx) as typeof WebAssembly;
  const module = new ctxWasm.Module(readFileSync(wasmPath));
  const bytes = readFileSync(wasmPath);
  const proc = new Processor({
    processorOptions: useBytes ? { bytes: bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) } : { module },
  });
  for (let i = 0; i + 128 <= signal.length; i += 128) {
    ctx.currentTime = i / sampleRate;
    proc.process([[signal.subarray(i, i + 128)]]);
  }
  return messages.filter((m) => m.type === "frame");
}

function sine(hz: number, sr: number, seconds: number, amp = 0.5): Float32Array {
  const out = new Float32Array(Math.round(sr * seconds));
  for (let i = 0; i < out.length; i++) out[i] = amp * Math.sin((2 * Math.PI * hz * i) / sr);
  return out;
}

// I CI skal WASM være bygd (`pnpm build:wasm`), så der feiler testen i stedet for å hoppe over.
describe.skipIf(!built && !process.env.CI)("pitch-worklet (ekte WASM i Node)", () => {
  it.each([
    [48000, 440, 69],
    [44100, 261.6256, 60],
    [48000, 196, 55],
    [44100, 110, 45],
  ])("%i Hz samplerate, %f Hz gir MIDI %i", (sr, hz, midi) => {
    const frames = runWorklet(sr, sine(hz, sr, 1));
    expect(frames.length).toBeGreaterThan(30);
    for (const f of frames.slice(2)) {
      expect(f.midi).not.toBeNull();
      expect(Math.abs((f.midi as number) - midi)).toBeLessThan(0.1);
      expect(f.clarity).toBeGreaterThan(0.9);
    }
  });

  it("virker også når WASM kommer som rå bytes (reserve)", () => {
    const frames = runWorklet(48000, sine(440, 48000, 0.5), true);
    expect(frames.at(-1)?.midi).toBeCloseTo(69, 1);
  });

  it("gir midi null for stillhet og for svak lyd", () => {
    const quiet = runWorklet(48000, sine(440, 48000, 0.5, 0.001));
    expect(quiet.length).toBeGreaterThan(5);
    expect(quiet.every((f) => f.midi === null)).toBe(true);
  });

  it("gir en måling hvert ca. 21 ms, med centerTime som øker jevnt", () => {
    const frames = runWorklet(48000, sine(330, 48000, 1));
    for (let i = 1; i < frames.length; i++) {
      const dt = frames[i]!.centerTime - frames[i - 1]!.centerTime;
      expect(dt).toBeCloseTo(1024 / 48000, 6);
    }
  });
});
