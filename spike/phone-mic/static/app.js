// Testside for mobilmikrofon. Ingen eksterne kall; alt serveres av verten.
// Transportene ligger bak samme grensesnitt: { name, open(onMessage, onClosed), send(obj), close() }.
"use strict";

const $ = (id) => document.getElementById(id);
const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const PLAYER_ID = "spike-" + Math.random().toString(36).slice(2, 6);
const CLIENT_ID = Math.random().toString(36).slice(2, 12);

// ---------- logg og feil ----------

const logEl = $("log");
function log(line) {
  const t = (performance.now() / 1000).toFixed(2).padStart(7);
  logEl.value += `[${t}] ${line}\n`;
  if (logEl.value.length > 20000) logEl.value = logEl.value.slice(-15000);
  logEl.scrollTop = logEl.scrollHeight;
}
function reportToHost(line) {
  // Går over vanlig HTTPS-fetch, så det virker selv når wss feiler.
  fetch("/api/log", { method: "POST", body: line, headers: { "content-type": "text/plain" } }).catch(() => {});
}
function showError(text) {
  const el = $("err");
  el.style.display = "block";
  el.textContent = text;
  log("FEIL: " + text.replace(/\n/g, " / "));
  reportToHost("FEIL: " + text.replace(/\n/g, " / "));
}
function clearError() {
  $("err").style.display = "none";
}
window.addEventListener("error", (e) => showError("Uventet feil på siden: " + e.message));
window.addEventListener("unhandledrejection", (e) => showError("Uventet feil på siden: " + (e.reason && e.reason.message || e.reason)));

// ---------- hjelpere ----------

function median(a) {
  if (!a.length) return NaN;
  const s = [...a].sort((x, y) => x - y);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}
const fmt = (v, d = 1) => (isFinite(v) ? v.toFixed(d) + " ms" : "–");
function noteText(midi) {
  const r = Math.round(midi);
  const cents = Math.round((midi - r) * 100);
  const name = NAMES[((r % 12) + 12) % 12] + (Math.floor(r / 12) - 1);
  return { name, cents: (cents >= 0 ? "+" : "") + cents + " cent" };
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---------- transporter ----------

class TransportError extends Error {}

class WssTransport {
  constructor() { this.name = "(a) wss:// WebSocket"; this.ws = null; }
  open(onMessage, onClosed) {
    return new Promise((resolve, reject) => {
      const secure = location.protocol === "https:";
      if (!secure) this.name = "(a) ws:// (lokal test uten TLS)";
      const url = `${secure ? "wss" : "ws"}://${location.host}/ws`;
      log("Åpner " + url);
      let opened = false;
      let ws;
      try { ws = new WebSocket(url); } catch (e) {
        return reject(new TransportError("Nettleseren nektet å lage WebSocket-forbindelsen: " + e.message));
      }
      this.ws = ws;
      const timer = setTimeout(() => {
        if (opened) return;
        reject(new TransportError(
          "wss:// svarte ikke innen 8 sekunder.\n" +
          "Sannsynlig årsak på iPhone: Safari stoler ikke på det selvsignerte sertifikatet for WebSocket, selv om siden åpnet etter at du godtok varselet.\n" +
          "Prøv transport (b) og skriv «virker ikke» for (a) i tabellen."));
        try { ws.close(); } catch (_) {}
      }, 8000);
      ws.onopen = () => { opened = true; clearTimeout(timer); resolve(); };
      ws.onmessage = (ev) => onMessage(ev.data);
      ws.onerror = () => log("WebSocket meldte feil (nettleseren oppgir ikke hvorfor).");
      ws.onclose = (ev) => {
        clearTimeout(timer);
        if (!opened) {
          reject(new TransportError(
            `wss:// kom aldri opp (lukket med kode ${ev.code}).\n` +
            "Vanligste årsaker: Safari avviser selvsignert sertifikat for WebSocket (kjent iPhone-problem), eller port 7443 er blokkert på dette nettet.\n" +
            "Prøv transport (b), og skriv «virker ikke» for (a) i tabellen."));
        } else {
          onClosed("WebSocket ble lukket (kode " + ev.code + ").");
        }
      };
    });
  }
  async send(obj) {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) throw new TransportError("WebSocket er ikke åpen.");
    this.ws.send(JSON.stringify(obj));
  }
  close() { try { this.ws && this.ws.close(); } catch (_) {} }
}

class PostSseTransport {
  constructor() { this.name = "(b) fetch POST + SSE"; this.es = null; }
  open(onMessage, onClosed) {
    return new Promise((resolve, reject) => {
      const url = `/api/events?client=${CLIENT_ID}`;
      log("Åpner SSE-strøm " + url);
      let opened = false;
      const es = new EventSource(url);
      this.es = es;
      const timer = setTimeout(() => {
        if (opened) return;
        es.close();
        reject(new TransportError("SSE-strømmen kom ikke opp innen 8 sekunder. Sjekk at mobil og vert er på samme nett og at port 7443 ikke er blokkert."));
      }, 8000);
      es.onmessage = (ev) => {
        if (!opened) { opened = true; clearTimeout(timer); resolve(); }
        onMessage(ev.data);
      };
      es.onerror = () => {
        if (!opened) {
          clearTimeout(timer);
          es.close();
          reject(new TransportError("SSE-strømmen kunne ikke åpnes. Sertifikatet er kanskje ikke godtatt, eller verten er utenfor rekkevidde."));
        } else {
          log("SSE-strømmen ble brutt. Nettleseren prøver å koble til igjen.");
          onClosed("SSE-strømmen ble brutt.");
        }
      };
    });
  }
  async send(obj) {
    let res;
    try {
      res = await fetch(`/api/msg?client=${CLIENT_ID}`, { method: "POST", body: JSON.stringify(obj), headers: { "content-type": "text/plain" } });
    } catch (e) {
      throw new TransportError("fetch-POST feilet: " + (e && e.message || e));
    }
    if (!res.ok) throw new TransportError(`fetch-POST ga HTTP ${res.status}` + (res.status === 409 ? " (SSE-strømmen er ikke åpen)" : ""));
  }
  close() { try { this.es && this.es.close(); } catch (_) {} }
}

// ---------- økt ----------

let sess = null;

function newSession(kind, source) {
  return {
    transport: kind === "wss" ? new WssTransport() : new PostSseTransport(),
    source,
    ctx: null, stream: null, node: null, synthTimer: null, flushTimer: null, pingTimer: null,
    pings: new Map(), pingId: 0,
    samples: [], // { rtt, offset } siste 10
    offset: 0, synced: false,
    buf: [], seq: 0, sentAt: new Map(), sent: 0, acked: 0, sendFails: 0,
    lat: [], pktRtt: [],
    stopped: false,
  };
}

function setStatus(text, cls) {
  const el = $("status");
  el.textContent = text;
  el.className = cls || "";
}

function onServerMessage(s, raw) {
  let m;
  try { m = JSON.parse(raw); } catch (_) { return; }
  const now = performance.now();
  if (m.type === "pong") {
    const sent = s.pings.get(m.id);
    if (sent === undefined) return;
    s.pings.delete(m.id);
    const rtt = now - sent;
    const offset = m.hostTime - (sent + rtt / 2);
    s.samples.push({ rtt, offset });
    if (s.samples.length > 10) s.samples.shift();
    s.offset = median(s.samples.map((x) => x.offset));
    $("rtt").textContent = fmt(median(s.samples.map((x) => x.rtt))) + ` (${s.samples.length} målinger)`;
    $("offset").textContent = (s.offset / 1000).toFixed(3) + " s";
  } else if (m.type === "ack") {
    s.acked++;
    s.lat.push(m.meanMs);
    if (s.lat.length > 50) s.lat.shift();
    const at = s.sentAt.get(m.seq);
    if (at !== undefined) {
      s.sentAt.delete(m.seq);
      s.pktRtt.push(now - at);
      if (s.pktRtt.length > 50) s.pktRtt.shift();
    }
    s.lastLat = m.lastMs;
    s.maxLat = Math.max(...s.lat.map((_, i) => s.lat[i]), m.maxMs);
    $("counts").textContent = `${s.sent} / ${s.acked}`;
    $("lat1").textContent = fmt(m.lastMs);
    $("latMean").textContent = fmt(s.lat.reduce((a, b) => a + b, 0) / s.lat.length);
    $("latMax").textContent = fmt(Math.max(m.maxMs, ...s.lat));
    $("pktRtt").textContent = fmt(median(s.pktRtt)) + " (median)";
    if (s.acked % 10 === 1) log(`pakke ${m.seq}: enveis siste ${m.lastMs.toFixed(1)} ms, snitt ${m.meanMs.toFixed(1)} ms, rundtur ${s.pktRtt.length ? s.pktRtt[s.pktRtt.length - 1].toFixed(1) : "–"} ms`);
  }
}

function sendPing(s) {
  const id = ++s.pingId;
  const t = performance.now();
  s.pings.set(id, t);
  if (s.pings.size > 50) s.pings.delete(s.pings.keys().next().value);
  return s.transport.send({ type: "ping", id, clientSent: t });
}

async function syncClock(s) {
  log("Klokkesynk: 10 ping/pong");
  for (let i = 0; i < 10; i++) {
    await sendPing(s);
    await sleep(120);
  }
  // Vent til alle svar er inne (maks 3 s).
  for (let i = 0; i < 30 && s.samples.length < 10; i++) await sleep(100);
  if (s.samples.length < 10) {
    log(`Bare ${s.samples.length} av 10 pong kom tilbake. Fortsetter med det vi har.`);
    if (!s.samples.length) throw new TransportError("Ingen pong kom tilbake fra verten. Forbindelsen er åpen, men svar kommer ikke fram.");
  }
  s.synced = true;
  log(`Klokkesynk ferdig. Rundtur median ${median(s.samples.map((x) => x.rtt)).toFixed(1)} ms, forskjell ${(s.offset / 1000).toFixed(3)} s`);
}

function pushFrame(s, midi, clarity, rms, tClient) {
  s.buf.push({ playerId: PLAYER_ID, t: tClient + s.offset, midi, clarity, rms });
  // visning
  const ok = midi !== null && isFinite(midi);
  if (ok) {
    const n = noteText(midi);
    $("note").textContent = n.name;
    $("cents").textContent = n.cents;
  } else {
    $("note").textContent = "–";
    $("cents").innerHTML = "&nbsp;";
  }
  $("vol").style.width = Math.min(100, Math.sqrt(rms) * 140) + "%";
  $("rmsText").textContent = rms.toFixed(3);
  $("clarText").textContent = clarity.toFixed(2);
}

function startFlushing(s) {
  s.flushTimer = setInterval(async () => {
    if (!s.buf.length || s.stopped) return;
    const frames = s.buf.splice(0);
    const seq = ++s.seq;
    s.sentAt.set(seq, performance.now());
    if (s.sentAt.size > 200) s.sentAt.delete(s.sentAt.keys().next().value);
    s.sent++;
    try {
      await s.transport.send({ type: "frames", seq, frames });
      s.sendFails = 0;
    } catch (e) {
      s.sendFails++;
      if (s.sendFails === 3) showError("Sending av pakker feiler gjentatte ganger.\n" + e.message);
    }
    $("counts").textContent = `${s.sent} / ${s.acked}`;
  }, 100);
  s.pingTimer = setInterval(() => { if (!s.stopped) sendPing(s).catch(() => {}); }, 5000);
}

async function startMic(s) {
  // Må kalles direkte fra trykket: iOS krever brukerhandling for AudioContext.
  const AC = window.AudioContext || window.webkitAudioContext;
  s.ctx = new AC({ latencyHint: "interactive" });
  s.ctx.resume();
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
    throw new TransportError("Nettleseren gir ikke tilgang til mikrofon på denne siden. Det skjer når siden ikke er åpnet over https:// (eller localhost). Adressen må starte med https://.");
  }
  try {
    s.stream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 },
    });
  } catch (e) {
    const why = {
      NotAllowedError: "Du (eller nettleseren) avslo mikrofontilgang. Gi tillatelse i nettleserens innstillinger for siden og prøv igjen.",
      NotFoundError: "Fant ingen mikrofon på enheten.",
      NotReadableError: "Mikrofonen er i bruk av en annen app.",
    }[e.name] || "Kunne ikke åpne mikrofonen: " + e.name + " " + e.message;
    throw new TransportError(why);
  }
  const track = s.stream.getAudioTracks()[0];
  log("Mikrofon: " + (track && track.label || "ukjent") + ", samplerate " + s.ctx.sampleRate);
  $("sr").textContent = s.ctx.sampleRate + " Hz";
  await s.ctx.audioWorklet.addModule("/pitch-worklet.js");
  const src = s.ctx.createMediaStreamSource(s.stream);
  s.node = new AudioWorkletNode(s.ctx, "pitch-processor", { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1] });
  const mute = s.ctx.createGain();
  mute.gain.value = 0;
  src.connect(s.node).connect(mute).connect(s.ctx.destination);
  s.node.port.onmessage = (ev) => {
    const { hz, clarity, rms, windowMs } = ev.data;
    const tClient = performance.now() - windowMs;
    // Portene (klarhet, 75–950 Hz, RMS) ligger i worklet-koden; hz = 0 betyr ingen tone.
    const midi = hz > 0 ? 69 + 12 * Math.log2(hz / 440) : null;
    pushFrame(s, midi, clarity, rms, tClient);
  };
}

function startSynth(s) {
  $("sr").textContent = "(syntetisk)";
  const t0 = performance.now();
  s.synthTimer = setInterval(() => {
    const t = performance.now();
    const x = (t - t0) / 1000;
    const midi = 64 + 7 * Math.sin(x * 0.8) + 0.3 * Math.sin(x * 40); // ca. E4 med vibrato
    const rms = 0.08 + 0.05 * Math.sin(x * 3);
    pushFrame(s, midi, 0.95, rms, t);
  }, 20);
}

async function start() {
  if (sess) return;
  clearError();
  logEl.value = "";
  const kind = document.querySelector('input[name="tr"]:checked').value;
  const source = document.querySelector('input[name="src"]:checked').value;
  const s = newSession(kind, source);
  sess = s;
  $("start").disabled = true;
  $("stop").disabled = false;
  for (const id of ["rtt", "offset", "lat1", "latMean", "latMax", "pktRtt"]) $(id).textContent = "–";
  $("counts").textContent = "0 / 0";
  log(`Enhet: ${navigator.userAgent}`);
  log(`Side: ${location.href}, sikker kontekst: ${window.isSecureContext}`);
  try {
    if (source === "mic") {
      setStatus("ber om mikrofon …");
      await startMic(s);
    }
    setStatus("kobler til …");
    const opening = s.transport.open(
      (raw) => onServerMessage(s, raw),
      (why) => { if (!s.stopped) { showError(why + " Trykk Start for å prøve igjen."); setStatus("brutt", "bad"); } }
    );
    await opening;
    $("trName").textContent = s.transport.name;
    log("Transport oppe: " + s.transport.name);
    await s.transport.send({ type: "hello", ua: navigator.userAgent, transport: s.transport.name, sampleRate: s.ctx ? s.ctx.sampleRate : null });
    setStatus("synkroniserer klokke …");
    await syncClock(s);
    if (s.stopped) return;
    startFlushing(s);
    if (source === "synth") startSynth(s);
    setStatus("sender", "ok");
  } catch (e) {
    if (s.stopped) return;
    setStatus("feilet", "bad");
    showError(e instanceof TransportError ? e.message : "Uventet feil: " + (e && e.stack || e));
    stop(true);
  }
}

function stop(keepError) {
  const s = sess;
  if (!s) return;
  s.stopped = true;
  clearInterval(s.synthTimer); clearInterval(s.flushTimer); clearInterval(s.pingTimer);
  try { s.node && s.node.disconnect(); } catch (_) {}
  try { s.stream && s.stream.getTracks().forEach((t) => t.stop()); } catch (_) {}
  try { s.ctx && s.ctx.close(); } catch (_) {}
  s.transport.close();
  sess = null;
  $("start").disabled = false;
  $("stop").disabled = true;
  if (!keepError) setStatus("stoppet");
}

$("start").addEventListener("click", start);
$("stop").addEventListener("click", () => stop(false));
$("copy").addEventListener("click", async () => {
  try { await navigator.clipboard.writeText(logEl.value); $("copy").textContent = "Kopiert"; }
  catch (_) { logEl.select(); document.execCommand("copy"); $("copy").textContent = "Kopiert"; }
  setTimeout(() => ($("copy").textContent = "Kopier"), 1500);
});

log(`Klar. Side ${location.origin}, sikker kontekst: ${window.isSecureContext}`);
