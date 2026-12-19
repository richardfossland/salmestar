import type { PitchFrame } from "@salmestar/protocol";
import { AudioContextSource, PitchNode, SongClock, SongPlayer, loadAudio, openMic, type Mic } from "../src";
import wavUrl from "../../../songs-dev/skala-test/audio.wav?url";
import workletUrl from "../../../crates/pitch-wasm/pkg/pitch-worklet.js?url";
import wasmUrl from "../../../crates/pitch-wasm/pkg/pitch_wasm_bg.wasm?url";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const NOTE = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const noteName = (m: number) => `${NOTE[((Math.round(m) % 12) + 12) % 12]}${Math.floor(Math.round(m) / 12) - 1}`;

function log(s: string) {
  const el = $("log");
  el.textContent += `${new Date().toISOString().slice(11, 23)} ${s}\n`;
  el.scrollTop = el.scrollHeight;
  console.log(s);
}
const setStatus = (s: string) => ($("status").textContent = s);

let ctx: AudioContext;
let source: AudioContextSource;
let clock: SongClock;
let player: SongPlayer;
let pitch: PitchNode;
let mic: Mic | null = null;
let osc: OscillatorNode | null = null;
const frames: PitchFrame[] = [];
let frameCount = 0;
let rateStart = performance.now();

// Målinger av klokka
const stats = { perf0: 0, song0: 0, minDrift: 0, maxDrift: 0, n: 0, mean: 0, m2: 0, lastPerf: 0, lastSong: 0, backwards: 0, drift: 0 };

function resetStats() {
  Object.assign(stats, { perf0: 0, song0: 0, minDrift: Infinity, maxDrift: -Infinity, n: 0, mean: 0, m2: 0, lastPerf: 0, lastSong: 0, backwards: 0, drift: 0 });
}

function tick() {
  requestAnimationFrame(tick);
  if (!clock) return;
  clock.poll();
  const perf = performance.now();
  const song = clock.songMs();
  $("songms").textContent = `${song.toFixed(0)} ms`;
  $("latency").textContent = `${(clock.latencySec * 1000).toFixed(1)} ms (outputLatency ${((ctx.outputLatency ?? 0) * 1000).toFixed(1)}, baseLatency ${(ctx.baseLatency * 1000).toFixed(1)})`;
  $("source").textContent = source.fallback ? "currentTime − latency (ingen getOutputTimestamp)" : "getOutputTimestamp()";
  if (clock.isRunning) {
    if (!stats.perf0) {
      stats.perf0 = perf;
      stats.song0 = song;
      stats.lastPerf = perf;
      stats.lastSong = song;
    } else {
      stats.drift = song - stats.song0 - (perf - stats.perf0);
      stats.minDrift = Math.min(stats.minDrift, stats.drift);
      stats.maxDrift = Math.max(stats.maxDrift, stats.drift);
      const jitter = song - stats.lastSong - (perf - stats.lastPerf);
      if (song < stats.lastSong) stats.backwards++;
      stats.n++;
      const d = jitter - stats.mean;
      stats.mean += d / stats.n;
      stats.m2 += d * (jitter - stats.mean);
      stats.lastPerf = perf;
      stats.lastSong = song;
      $("drift").textContent = `${stats.drift.toFixed(2)} / ${stats.minDrift.toFixed(2)} / ${stats.maxDrift.toFixed(2)} ms`;
      $("jitter").textContent = `${Math.sqrt(stats.m2 / Math.max(1, stats.n - 1)).toFixed(3)} ms (${stats.n} rammer)`;
      $("backwards").textContent = String(stats.backwards);
    }
  }
  if (perf - rateStart > 1000) {
    $("rate").textContent = `${((frameCount * 1000) / (perf - rateStart)).toFixed(1)}`;
    frameCount = 0;
    rateStart = perf;
  }
}

function onFrame(f: PitchFrame) {
  frameCount++;
  frames.push(f);
  if (frames.length > 2000) frames.shift();
  if (f.midi === null) {
    $("note").textContent = "–";
    $("midi").textContent = "ingen tone";
    $("freq").textContent = "–";
  } else {
    const cents = (f.midi - Math.round(f.midi)) * 100;
    $("note").textContent = `${noteName(f.midi)} ${cents >= 0 ? "+" : ""}${cents.toFixed(0)} cent`;
    $("midi").textContent = f.midi.toFixed(2);
    $("freq").textContent = `${(440 * 2 ** ((f.midi - 69) / 12)).toFixed(1)} Hz`;
  }
  $("clar").textContent = `${f.clarity.toFixed(2)} / ${f.rms.toFixed(3)}`;
  $("ft").textContent = `${f.t.toFixed(0)} ms`;
}

$("init").onclick = async () => {
  try {
    $<HTMLButtonElement>("init").disabled = true;
    ctx = new AudioContext({ latencyHint: "interactive" });
    await ctx.resume();
    source = new AudioContextSource(ctx);
    clock = new SongClock(source);
    clock.poll();
    setStatus("Laster sang og WASM …");
    const buf = await loadAudio(ctx, wavUrl);
    player = new SongPlayer(ctx, clock, buf);
    player.onEnded = () => {
      setStatus("Ferdig.");
      log(`ferdig; avvik ${stats.drift.toFixed(2)} ms, maks/min ${stats.maxDrift.toFixed(2)}/${stats.minDrift.toFixed(2)}, bakover ${stats.backwards}`);
    };
    pitch = await PitchNode.create(ctx, { workletUrl, wasmUrl });
    pitch.attach("demo", clock, onFrame);
    log(`klar (wasm via ${pitch.mode}): ${ctx.sampleRate} Hz, sang ${buf.duration.toFixed(2)} s, tilstand ${ctx.state}`);
    setStatus("Klar.");
    for (const id of ["play", "stop", "mic", "tone"]) $<HTMLButtonElement>(id).disabled = false;
    requestAnimationFrame(tick);
  } catch (e) {
    setStatus(`Feil: ${(e as Error).message}`);
    log(String((e as Error).stack ?? e));
  }
};

$("all").onclick = async () => {
  if (!ctx) $("init").click();
  while ($<HTMLButtonElement>("play").disabled) await new Promise((r) => setTimeout(r, 100));
  $("tone").click();
  $("play").click();
  const t0 = performance.now();
  await new Promise<void>((r) => {
    const prev = player.onEnded;
    player.onEnded = () => {
      player.onEnded = prev;
      prev?.();
      r();
    };
  });
  const toneFrames = frames.filter((f) => f.midi !== null);
  const midis = toneFrames.map((f) => f.midi as number).sort((a, b) => a - b);
  const median = midis[Math.floor(midis.length / 2)];
  log(
    `SELVTEST ${((performance.now() - t0) / 1000).toFixed(1)} s: ${toneFrames.length}/${frames.length} frames med tone, median MIDI ${median?.toFixed(2)} (ventet 69), ` +
      `klokkeavvik ${stats.minDrift.toFixed(2)}..${stats.maxDrift.toFixed(2)} ms, jitter ${Math.sqrt(stats.m2 / Math.max(1, stats.n - 1)).toFixed(3)} ms, bakover ${stats.backwards}, ` +
      `getOutputTimestamp ${source.fallback ? "NEI" : "ja"}, UA ${navigator.userAgent}`,
  );
  $("toneoff").click();
};

$("play").onclick = async () => {
  resetStats();
  await player.play(0);
  setStatus("Spiller skala-test …");
};
$("stop").onclick = () => {
  player.stop();
  setStatus("Stoppet.");
};
$("mic").onclick = async () => {
  try {
    mic?.stop();
    mic = await openMic(ctx);
    pitch.connectFrom(mic.source);
    log(`mikrofon på: ${JSON.stringify(mic.settings)}`);
    setStatus("Mikrofon på. Syng eller plystre.");
  } catch (e) {
    setStatus(`Mikrofon feilet: ${(e as Error).message}`);
    log(String(e));
  }
};
$("tone").onclick = () => {
  osc?.stop();
  osc = ctx.createOscillator();
  osc.frequency.value = Number($<HTMLInputElement>("hz").value);
  const g = ctx.createGain();
  g.gain.value = 0.3;
  osc.connect(g);
  pitch.connectFrom(g); // rett inn i detektoren, ingenting høres
  osc.start();
  $<HTMLButtonElement>("toneoff").disabled = false;
};
$("toneoff").onclick = () => {
  osc?.stop();
  osc = null;
};

// Til automatiske tester
(window as unknown as Record<string, unknown>).__demo = {
  get frames() { return frames; },
  get stats() { return stats; },
  get clock() { return clock; },
  get ctx() { return ctx; },
};
