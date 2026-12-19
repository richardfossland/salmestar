import { SongClock } from "./clock";

/** Dekoder lyd (wav, mp3, m4a) til en `AudioBuffer`. */
export async function decodeAudio(ctx: BaseAudioContext, data: ArrayBuffer): Promise<AudioBuffer> {
  // Safari eldre enn 14.1 støtter bare callback-formen; Promise-formen er ok nå.
  return await ctx.decodeAudioData(data);
}

export async function loadAudio(ctx: BaseAudioContext, url: string): Promise<AudioBuffer> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`Kunne ikke laste ${url}: ${res.status}`);
  return decodeAudio(ctx, await res.arrayBuffer());
}

/** Spiller en sang og holder `SongClock` i takt med lydutgangen. */
export class SongPlayer {
  private node: AudioBufferSourceNode | null = null;
  private readonly out: GainNode;
  onEnded: (() => void) | null = null;

  constructor(
    readonly ctx: AudioContext,
    readonly clock: SongClock,
    private readonly buffer: AudioBuffer,
  ) {
    this.out = ctx.createGain();
    this.out.connect(ctx.destination);
  }

  get durationMs(): number {
    return this.buffer.duration * 1000;
  }

  setVolume(v: number): void {
    this.out.gain.value = v;
  }

  /** Starter fra `fromMs`. `leadSec` er en kort forsinkelse så starten er nøyaktig planlagt. */
  async play(fromMs = 0, leadSec = 0.15): Promise<void> {
    this.stopNode();
    if (this.ctx.state !== "running") await this.ctx.resume();
    const src = this.ctx.createBufferSource();
    src.buffer = this.buffer;
    src.connect(this.out);
    const when = this.ctx.currentTime + leadSec;
    src.start(when, fromMs / 1000);
    src.onended = () => {
      if (this.node === src) {
        this.node = null;
        this.clock.stop(this.durationMs);
        this.onEnded?.();
      }
    };
    this.node = src;
    this.clock.poll();
    this.clock.start(when, fromMs);
  }

  stop(): void {
    this.stopNode();
    this.clock.stop(0);
  }

  pause(): number {
    const ms = this.clock.songMs();
    this.stopNode();
    this.clock.stop(ms);
    return ms;
  }

  private stopNode(): void {
    const n = this.node;
    this.node = null;
    if (n) {
      n.onended = null;
      try {
        n.stop();
      } catch {
        /* allerede stoppet */
      }
      n.disconnect();
    }
  }
}
