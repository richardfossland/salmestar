// Tonehøyde i AudioWorklet. Bundles med esbuild til ../static/pitch-worklet.js.
// pitchy (MIT, © Ian Johnson, McLeod pitch method) og fft.js (MIT, © Fedor Indutny) er bundlet inn,
// så ingenting hentes fra nettet ved kjøring.
import { PitchDetector } from "pitchy";

const WINDOW = 2048; // ca. 43 ms ved 48 kHz
const HOP = 1024; // en måling ca. hvert 21. ms ved 48 kHz

class PitchProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.buf = new Float32Array(WINDOW);
    this.filled = 0; // antall gyldige samples i buf (fyller opp første gang)
    this.sinceHop = 0;
    this.detector = PitchDetector.forFloat32Array(WINDOW);
    this.detector.minVolumeDecibels = -60;
  }

  process(inputs) {
    const ch = inputs[0] && inputs[0][0];
    if (!ch) return true;
    // Skyv inn nye samples fra høyre.
    const n = ch.length;
    this.buf.copyWithin(0, n);
    this.buf.set(ch, WINDOW - n);
    this.filled = Math.min(WINDOW, this.filled + n);
    this.sinceHop += n;
    if (this.filled === WINDOW && this.sinceHop >= HOP) {
      this.sinceHop = 0;
      let sum = 0;
      for (let i = 0; i < WINDOW; i++) sum += this.buf[i] * this.buf[i];
      const rms = Math.sqrt(sum / WINDOW);
      const [hz, clarity] = this.detector.findPitch(this.buf, sampleRate);
      this.port.postMessage({
        hz: hz > 0 && isFinite(hz) ? hz : 0,
        clarity,
        rms,
        // Vinduets midtpunkt ligger ca. WINDOW/2 samples bak «nå».
        windowMs: ((WINDOW / 2) / sampleRate) * 1000,
        audioTime: currentTime * 1000,
      });
    }
    return true;
  }
}

registerProcessor("pitch-processor", PitchProcessor);
