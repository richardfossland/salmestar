// AudioWorklet-prosessor for tonehøyde. Bygges sammen med wasm-bindgen-glue til
// `pkg/pitch-worklet.js` av `build.sh` (én fil, ingen import, virker i Chrome og Safari).
//
// WASM-modulen kommer ferdig kompilert som `WebAssembly.Module` i `processorOptions.module`
// (en AudioWorklet kan ikke `fetch`e), og instansieres synkront her. Reserve: `processorOptions.bytes`
// (ArrayBuffer) kompileres synkront her.
//
// Hver måling sendes til hovedtråden som
//   { midi: number | null, hz, clarity, rms, centerTime }
// der `centerTime` er AudioContext-tid (sekunder, samme akse som `currentTime`) for midten av
// analysevinduet. Omregning til sangtid gjøres på hovedtråden (se `stamp.ts`).
/* global wasm_bindgen, AudioWorkletProcessor, registerProcessor, sampleRate, currentTime */
class SalmeStarPitchProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const o = (options && options.processorOptions) || {};
    // Helst ferdig kompilert modul; ellers rå bytes (reserve hvis nettleseren ikke kan klone modulen).
    wasm_bindgen.initSync({ module: o.module || o.bytes });
    this.stream = new wasm_bindgen.PitchStream(sampleRate);
    this.halfWindowSec = this.stream.half_window() / sampleRate;
    this.port.onmessage = (e) => {
      if (e.data === "reset") this.stream.reset();
    };
    this.port.postMessage({ type: "ready", sampleRate });
  }

  process(inputs) {
    const channel = inputs[0] && inputs[0][0];
    if (!channel || channel.length === 0) return true;
    if (this.stream.push(channel) > 0) {
      const midi = this.stream.midi();
      this.port.postMessage({
        type: "frame",
        midi: Number.isNaN(midi) ? null : midi,
        hz: this.stream.hz(),
        clarity: this.stream.clarity(),
        rms: this.stream.rms(),
        // currentTime = starten av denne blokka; siste sample er én blokk senere.
        centerTime: currentTime + channel.length / sampleRate - this.halfWindowSec,
      });
    }
    return true;
  }
}

registerProcessor("salmestar-pitch", SalmeStarPitchProcessor);
