// W0 mobilside: leser mikrofonen (workleten fra spike/phone-mic, pitchy MIT), viser tonen, sender
// Frames via reléet og svarer på klokkesynk. Ingen eksterne kall.
"use strict";
const $ = (id) => document.getElementById(id);
const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const PROTOCOL_VERSION = 3; // = PROTOCOL_VERSION i @salmestar/protocol
const PLAYER_ID = "w0-" + Math.random().toString(36).slice(2, 6);
const params = new URLSearchParams(location.search);

function log(line) {
  const el = $("log");
  el.value += `[${(performance.now() / 1000).toFixed(2).padStart(7)}] ${line}\n`;
  if (el.value.length > 20000) el.value = el.value.slice(-15000);
  el.scrollTop = el.scrollHeight;
}
function showError(t) { $("err").textContent = t; log("FEIL: " + t); }
function median(a) {
  if (!a.length) return NaN;
  const s = [...a].sort((x, y) => x - y);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}
function noteText(midi) {
  const r = Math.round(midi);
  const cents = Math.round((midi - r) * 100);
  return { name: NAMES[((r % 12) + 12) % 12] + (Math.floor(r / 12) - 1), cents: (cents >= 0 ? "+" : "") + cents + " cent" };
}

let s = null;

function show(midi, clarity, rms) {
  if (midi != null) {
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

function wsUrl(code) {
  return `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/api/rooms/${code}/play`;
}
const send = (m) => { if (s && s.ws.readyState === 1) s.ws.send(JSON.stringify(m)); };

function ping() {
  const id = ++s.pingId;
  const t = performance.now();
  s.pings.set(id, t);
  if (s.pings.size > 50) s.pings.delete(s.pings.keys().next().value);
  // rttMs: siste målte rundtur, så vertssiden kan vise den også.
  send({ type: "ping", id, clientSent: t, rttMs: s.rtts.length ? s.rtts[s.rtts.length - 1] : undefined });
}

function onMessage(raw) {
  if (raw === "pong") return; // svar på keepalive
  const m = JSON.parse(raw);
  const now = performance.now();
  if (m.type === "pong") {
    const sent = s.pings.get(m.id);
    if (sent === undefined) return;
    s.pings.delete(m.id);
    const rtt = now - sent;
    s.rtts.push(rtt); if (s.rtts.length > 30) s.rtts.shift();
    s.offsets.push(m.hostTime - (sent + rtt / 2)); if (s.offsets.length > 10) s.offsets.shift();
    s.offset = median(s.offsets);
    $("rtt").textContent = `${median(s.rtts).toFixed(1)} / ${Math.max(...s.rtts).toFixed(1)} ms`;
    $("offset").textContent = (s.offset / 1000).toFixed(3) + " s";
  } else if (m.type === "hostStatus") {
    $("host").textContent = m.connected ? "tilkoblet" : "borte";
    $("host").className = m.connected ? "ok" : "bad";
    if (m.connected) sendJoin();
  } else if (m.type === "welcome") {
    log("Velkommen, spiller-id " + m.player.id);
  } else if (m.type === "rejected") {
    showError("Avvist av reléet: " + m.code);
  }
}

function sendJoin() {
  send({ type: "join", protocolVersion: PROTOCOL_VERSION, name: "Test " + PLAYER_ID, color: "#1d4ed8", avatar: "orgel", rejoin: null });
  for (let i = 0; i < 8; i++) setTimeout(() => s && ping(), i * 100);
}

function pushFrame(midi, clarity, rms, tClient) {
  // t = vertens klokke (ms) da lyden ble fanget.
  s.buf.push({ playerId: PLAYER_ID, t: tClient + s.offset, midi, clarity, rms });
  show(midi, clarity, rms);
}

async function startMic() {
  const AC = window.AudioContext || window.webkitAudioContext;
  s.ctx = new AC({ latencyHint: "interactive" });
  s.ctx.resume();
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) throw new Error("Mikrofon krever https:// eller localhost.");
  try {
    s.stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 } });
  } catch (e) {
    throw new Error({ NotAllowedError: "Mikrofontilgang ble avslått.", NotFoundError: "Fant ingen mikrofon." }[e.name] || "Mikrofonfeil: " + e.name);
  }
  await s.ctx.audioWorklet.addModule("pitch-worklet.js");
  const src = s.ctx.createMediaStreamSource(s.stream);
  s.node = new AudioWorkletNode(s.ctx, "pitch-processor", { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1] });
  const mute = s.ctx.createGain(); mute.gain.value = 0;
  src.connect(s.node).connect(mute).connect(s.ctx.destination);
  s.node.port.onmessage = (ev) => {
    const { hz, clarity, rms, windowMs } = ev.data;
    pushFrame(hz > 0 ? 69 + 12 * Math.log2(hz / 440) : null, clarity, rms, performance.now() - windowMs);
  };
}

// Falsk frame-kilde: sinus rundt E4 med vibrato, ca. 50 frames/s.
function startSynth() {
  const t0 = performance.now();
  s.synthTimer = setInterval(() => {
    const t = performance.now();
    const x = (t - t0) / 1000;
    pushFrame(64 + 7 * Math.sin(x * 0.8) + 0.3 * Math.sin(x * 40), 0.95, 0.08 + 0.05 * Math.sin(x * 3), t);
  }, 20);
}

async function start() {
  if (s) return;
  $("err").textContent = "";
  const code = $("room").value.trim().toUpperCase();
  if (code.length !== 4) return showError("Skriv inn romkoden (fire bokstaver).");
  s = { ws: null, ctx: null, stream: null, node: null, buf: [], pings: new Map(), pingId: 0, rtts: [], offsets: [], offset: 0, sent: 0, stopped: false };
  $("start").disabled = true; $("stop").disabled = false;
  try {
    if (!$("synth").checked) { $("status").textContent = "ber om mikrofon …"; await startMic(); }
    $("status").textContent = "kobler til …";
    s.ws = new WebSocket(wsUrl(code));
    s.ws.onmessage = (ev) => onMessage(ev.data);
    s.ws.onopen = () => { $("status").textContent = "sender"; $("status").className = "ok"; log("Koblet til rom " + code); };
    s.ws.onclose = (e) => { if (!s.stopped) { $("status").textContent = `brutt (${e.code})`; $("status").className = "bad"; } };
    if ($("synth").checked) startSynth();
    s.flush = setInterval(() => {
      if (!s.buf.length) return;
      // sentAt: samme klokke som t (vertens), så vertssiden kan skille buffring fra nettet.
      send({ type: "frames", frames: s.buf.splice(0), sentAt: performance.now() + s.offset });
      $("sent").textContent = ++s.sent;
    }, 100);
    s.pingTimer = setInterval(ping, 3000);
    s.keepalive = setInterval(() => { if (s.ws.readyState === 1) s.ws.send("ping"); }, 25000); // relé svarer "pong"
  } catch (e) {
    showError(e.message || String(e));
    stop();
  }
}

function stop() {
  if (!s) return;
  s.stopped = true;
  clearInterval(s.flush); clearInterval(s.pingTimer); clearInterval(s.keepalive); clearInterval(s.synthTimer);
  try { s.node && s.node.disconnect(); } catch (_) {}
  try { s.stream && s.stream.getTracks().forEach((t) => t.stop()); } catch (_) {}
  try { s.ctx && s.ctx.close(); } catch (_) {}
  try { s.ws && s.ws.close(1000); } catch (_) {}
  s = null;
  $("start").disabled = false; $("stop").disabled = true;
  $("status").textContent = "stoppet"; $("status").className = "dim";
}

$("start").addEventListener("click", start);
$("stop").addEventListener("click", stop);
if (params.get("room")) $("room").value = params.get("room");
if (params.has("synth")) $("synth").checked = true;
if (params.has("auto")) start();
log("Klar.");
