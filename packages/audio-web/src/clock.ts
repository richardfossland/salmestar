// Sangklokke fra Web Audio.
//
// Tre akser:
//  - «perf»: `performance.now()` i ms, kontinuerlig og jevn.
//  - «heard»: AudioContext-tid (s) for det som akkurat nå kommer ut av høyttaleren. Kilder
//    som planlegges med `start(when)` høres når heard-tiden når `when`.
//  - «render»: AudioContext-tid (s) som `currentTime` og AudioWorklet viser. Ligger
//    `latency` foran heard.
//
// `AudioContext.currentTime` går i trinn (en blokk à 128 samples eller mer), så sangtiden
// glattes: perf↔heard-forskjellen lavpassfiltreres (`TimeMapper`), og `SongClock.songMs()`
// aldri går bakover. Alt her er rent og testes uten nettleser.

/** Lavpassfilter på forskjellen mellom `performance.now()` og lydtid. */
export class TimeMapper {
  private offset: number | null = null;

  /**
   * @param alpha  filterstyrke per observasjon (0–1)
   * @param jumpSec  avvik større enn dette (s) regnes som hopp og setter forskjellen på nytt
   */
  constructor(
    private readonly alpha = 0.05,
    private readonly jumpSec = 0.1,
  ) {}

  get ready(): boolean {
    return this.offset !== null;
  }

  /** Én måling: på tidspunktet `perfMs` var lydtiden `audioSec`. */
  observe(perfMs: number, audioSec: number): void {
    const o = perfMs / 1000 - audioSec;
    if (this.offset === null || Math.abs(o - this.offset) > this.jumpSec) this.offset = o;
    else this.offset += this.alpha * (o - this.offset);
  }

  audioAt(perfMs: number): number {
    if (this.offset === null) throw new Error("TimeMapper har ingen observasjoner ennå");
    return perfMs / 1000 - this.offset;
  }

  perfAt(audioSec: number): number {
    if (this.offset === null) throw new Error("TimeMapper har ingen observasjoner ennå");
    return (audioSec + this.offset) * 1000;
  }
}

/** Én avlesning fra lydutgangen. */
export interface ClockSample {
  /** `performance.now()` (ms) da avlesningen gjelder. */
  perfMs: number;
  /** Lydtid (s) som høres akkurat da (heard-aksen). */
  heardSec: number;
  /** Lydkontekstens `currentTime` (render-aksen) på samme tidspunkt. */
  renderSec: number;
}

/** Kilde for avlesninger. `AudioContextSource` er den ekte; tester bruker en falsk. */
export interface ClockSource {
  /** `performance.now()` (ms). */
  nowMs(): number;
  sample(): ClockSample;
}

/** Leser tid fra en ekte `AudioContext`. */
export class AudioContextSource implements ClockSource {
  /** Satt til `true` hvis nettleseren mangler `getOutputTimestamp` og vi gjetter. */
  fallback = false;

  constructor(private readonly ctx: AudioContext) {}

  nowMs(): number {
    return performance.now();
  }

  sample(): ClockSample {
    const perfMs = performance.now();
    const renderSec = this.ctx.currentTime;
    const ts = typeof this.ctx.getOutputTimestamp === "function" ? this.ctx.getOutputTimestamp() : null;
    if (ts && ts.contextTime !== undefined && ts.performanceTime !== undefined && ts.performanceTime > 0) {
      // contextTime hører til performanceTime; regn frem til «nå».
      const heardSec = ts.contextTime + (perfMs - ts.performanceTime) / 1000;
      this.fallback = false;
      return { perfMs, heardSec, renderSec };
    }
    // Reserve (f.eks. Safari uten getOutputTimestamp): currentTime minus rapportert forsinkelse.
    this.fallback = true;
    const latency = (this.ctx.outputLatency || 0) + (this.ctx.baseLatency || 0);
    return { perfMs, heardSec: renderSec - latency, renderSec };
  }
}

export interface SongClockOptions {
  /** Ekstra inngangsforsinkelse (s) i mikrofonen, om kjent. Trekkes fra ved stempling. */
  inputLatencySec?: number;
  /** Filterstyrke for `TimeMapper`. */
  alpha?: number;
}

/**
 * Sangklokka. `songMs()` er sangposisjonen som høres akkurat nå, kontinuerlig og aldri bakover
 * (unntatt ved `start`, `seek` og `stop`).
 */
export class SongClock {
  private readonly mapper: TimeMapper;
  private anchorHeard = 0;
  private anchorSongMs = 0;
  private running = false;
  private frozenMs = 0;
  private lastMs = Number.NEGATIVE_INFINITY;
  private latency = 0;
  private latencyReady = false;
  private readonly inputLatencySec: number;

  constructor(
    private readonly source: ClockSource,
    opts: SongClockOptions = {},
  ) {
    this.mapper = new TimeMapper(opts.alpha);
    this.inputLatencySec = opts.inputLatencySec ?? 0;
  }

  /** Les kilden. Kall ofte (hver animasjonsramme), billig. */
  poll(): void {
    const s = this.source.sample();
    this.mapper.observe(s.perfMs, s.heardSec);
    const l = Math.max(0, s.renderSec - s.heardSec);
    if (!this.latencyReady) {
      this.latency = l;
      this.latencyReady = true;
    } else {
      this.latency += 0.05 * (l - this.latency);
    }
  }

  /** Utgangsforsinkelsen (s): render-tid minus det som høres. */
  get latencySec(): number {
    return this.latency;
  }

  get isRunning(): boolean {
    return this.running;
  }

  /**
   * Lyden planlagt med `source.start(whenSec, …)` høres når heard-tiden når `whenSec`, og da er
   * sangposisjonen `songMsAtWhen`.
   */
  start(whenSec: number, songMsAtWhen: number): void {
    this.anchorHeard = whenSec;
    this.anchorSongMs = songMsAtWhen;
    this.running = true;
    this.lastMs = Number.NEGATIVE_INFINITY;
  }

  /** Fryser klokka ved gjeldende posisjon. */
  pause(): void {
    if (!this.running) return;
    this.frozenMs = this.songMs();
    this.running = false;
  }

  stop(songMs = 0): void {
    this.running = false;
    this.frozenMs = songMs;
    this.lastMs = Number.NEGATIVE_INFINITY;
  }

  /** Sangposisjon (ms) som høres nå. */
  songMs(perfMs: number = this.source.nowMs()): number {
    if (!this.running) return this.frozenMs;
    const raw = this.songMsAtHeard(this.mapper.audioAt(perfMs));
    this.lastMs = Math.max(this.lastMs, raw);
    return this.lastMs;
  }

  /** Sangposisjon (ms) for en heard-tid. */
  songMsAtHeard(heardSec: number): number {
    return this.anchorSongMs + (heardSec - this.anchorHeard) * 1000;
  }

  /**
   * Sangposisjon (ms) som ble hørt da lyden som nå behandles i en AudioWorklet (render-tid
   * `renderSec`) ble fanget i mikrofonen. Trekker fra utgangs- og inngangsforsinkelsen.
   * Resten (høyttaler → luft → mikrofon) er kalibreringens jobb.
   */
  songMsAtRender(renderSec: number): number {
    return this.songMsAtHeard(renderSec - this.latency - this.inputLatencySec);
  }
}

/**
 * Klokke for mobilen. Mobilen spiller ikke av noe selv, men får sangtid fra verten via
 * klokkesynk: `offsetMs` er «vertens sangtid minus egen `performance.now()`» (ms). Mobilen kaller
 * `setOffset` for hver ping/pong. Samme `TimeMapper` gjør render-tid om til perf-tid.
 */
export class OffsetClock {
  private readonly mapper: TimeMapper;
  private offsetMs: number | null = null;

  constructor(
    private readonly source: ClockSource,
    private readonly inputLatencySec = 0,
    alpha?: number,
  ) {
    this.mapper = new TimeMapper(alpha);
  }

  poll(): void {
    const s = this.source.sample();
    // Her brukes render-aksen: mikrofonen står på samme akse som `currentTime`.
    this.mapper.observe(s.perfMs, s.renderSec);
  }

  /** Vertens sangtid minus lokal `performance.now()`, i ms. */
  setOffset(offsetMs: number): void {
    this.offsetMs = offsetMs;
  }

  get synced(): boolean {
    return this.offsetMs !== null && this.mapper.ready;
  }

  /** Sangtid (ms) for lyd fanget ved render-tid `renderSec`. */
  songMsAtRender(renderSec: number): number {
    if (this.offsetMs === null) throw new Error("Klokka er ikke synkronisert");
    return this.mapper.perfAt(renderSec - this.inputLatencySec) + this.offsetMs;
  }
}
