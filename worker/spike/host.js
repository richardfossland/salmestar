// W0 vertsside: lager rom, viser QR/kode, svarer på klokkesynk og tegner tonekurven.
// Ingen eksterne kall. Frames er {playerId, t, midi, clarity, rms}; t er vertens klokke (ms, performance.now).
"use strict";
const $ = (id) => document.getElementById(id);
const COLORS = ["#f2c14e", "#5fd38d", "#6ea8ff", "#ff7aa8", "#c490ff", "#ff9d5c"];
const WINDOW_MS = 10000;

function log(line) {
  const el = $("log");
  el.value += `[${(performance.now() / 1000).toFixed(2).padStart(7)}] ${line}\n`;
  if (el.value.length > 20000) el.value = el.value.slice(-15000);
  el.scrollTop = el.scrollHeight;
}

const stats = {
  net: [], tot: [], rtt: [],
};
function pct(a, p) {
  if (!a.length) return NaN;
  const s = [...a].sort((x, y) => x - y);
  return s[Math.min(s.length - 1, Math.floor(p * s.length))];
}
const fmt = (v) => (isFinite(v) ? v.toFixed(1) : "–");
function showStats() {
  for (const k of ["net", "tot", "rtt"]) {
    const a = stats[k];
    $(k + "Med").textContent = fmt(pct(a, 0.5));
    $(k + "P95").textContent = fmt(pct(a, 0.95));
    $(k + "Max").textContent = fmt(a.length ? Math.max(...a) : NaN);
    $(k + "N").textContent = a.length;
  }
}
function push(list, v) {
  list.push(v);
  if (list.length > 300) list.shift();
}

const points = new Map(); // conn → [{t, midi}]
const colorOf = new Map();
let packets = 0;
let ws = null;
let room = null;
let keepalive = null;

async function create() {
  $("create").disabled = true;
  const res = await fetch("/api/rooms", { method: "POST" });
  if (!res.ok) throw new Error("Kunne ikke lage rom: HTTP " + res.status);
  room = await res.json();
  $("code").textContent = room.code;
  const joinUrl = `${location.origin}/spike/phone.html?room=${room.code}`;
  $("url").textContent = joinUrl;
  const qr = qrcode(0, "M");
  qr.addData(joinUrl);
  qr.make();
  $("qr").innerHTML = qr.createSvgTag({ cellSize: 4, margin: 2, scalable: true });
  connect();
}

function connect() {
  const proto = location.protocol === "https:" ? "wss" : "ws";
  // Vertstokenet sendes som under-protokoll, ikke i URL-en.
  ws = new WebSocket(`${proto}://${location.host}/api/rooms/${room.code}/host`, ["salmestar", "token." + room.hostToken]);
  ws.onopen = () => {
    $("status").textContent = "koblet til reléet"; $("status").className = "ok";
    clearInterval(keepalive);
    keepalive = setInterval(() => { if (ws.readyState === 1) ws.send("ping"); }, 25000); // relé svarer "pong"
  };
  ws.onclose = (e) => {
    clearInterval(keepalive);
    if (e.code === 4000) {
      // Kode 4000: en annen fane har overtatt rommet. Ikke koble til igjen, ellers slår fanene hverandre ut.
      $("status").textContent = "rommet er overtatt av en annen fane";
      $("status").className = "bad";
      return;
    }
    $("status").textContent = `brutt (${e.code}), kobler til igjen …`;
    $("status").className = "bad";
    setTimeout(connect, 1000);
  };
  ws.onmessage = (ev) => { if (ev.data !== "pong") onRelay(JSON.parse(ev.data)); };
}

function send(m) { if (ws && ws.readyState === 1) ws.send(JSON.stringify(m)); }

const players = new Set();
function onRelay(m) {
  const now = performance.now();
  switch (m.type) {
    case "ready":
      players.clear();
      m.conns.forEach((c) => players.add(c));
      log(`Klar, rom ${m.code}, ${m.conns.length} mobiler`);
      break;
    case "playerConnected": players.add(m.conn); log("Mobil koblet til: " + m.conn); break;
    case "playerDisconnected": players.delete(m.conn); points.delete(m.conn); log("Mobil borte: " + m.conn); break;
    case "fromPlayer": onPlayer(m.conn, m.msg, now); break;
  }
  $("players").textContent = players.size;
}

function onPlayer(conn, msg, now) {
  if (msg.type === "join") {
    send({ type: "toPlayer", conn, msg: { type: "welcome", protocolVersion: msg.protocolVersion,
      rejoinKey: crypto.randomUUID(),
      player: { id: conn, name: msg.name, color: msg.color, avatar: msg.avatar, source: { kind: "phone" }, latencyMs: 0, connected: true } } });
  } else if (msg.type === "ping") {
    send({ type: "toPlayer", conn, msg: { type: "pong", id: msg.id, clientSent: msg.clientSent, hostTime: now } });
    if (typeof msg.rttMs === "number") push(stats.rtt, msg.rttMs); // siste målte rundtur, meldt av mobilen
  } else if (msg.type === "frames") {
    packets++;
    if (typeof msg.sentAt === "number") push(stats.net, now - msg.sentAt);
    const arr = points.get(conn) || [];
    for (const f of msg.frames) {
      // Verten stoler ikke på playerId fra mobilen; spilleren er den som hører til conn.
      f.playerId = conn;
      push(stats.tot, now - f.t);
      arr.push({ t: f.t, midi: f.midi });
    }
    points.set(conn, arr);
    if (!colorOf.has(conn)) colorOf.set(conn, COLORS[colorOf.size % COLORS.length]);
  }
}

function draw() {
  const c = $("curve");
  const g = c.getContext("2d");
  const W = c.width, H = c.height;
  g.clearRect(0, 0, W, H);
  g.strokeStyle = "#2c2748"; g.fillStyle = "#6f6a8a"; g.font = "12px sans-serif";
  const lo = 45, hi = 84;
  for (let n = 48; n <= 84; n += 12) {
    const y = H - ((n - lo) / (hi - lo)) * H;
    g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke();
    g.fillText("C" + (n / 12 - 1), 4, y - 3);
  }
  const now = performance.now();
  for (const [conn, arr] of points) {
    while (arr.length && arr[0].t < now - WINDOW_MS) arr.shift();
    g.strokeStyle = colorOf.get(conn) || "#fff"; g.lineWidth = 3; g.beginPath();
    let pen = false;
    for (const p of arr) {
      if (p.midi == null) { pen = false; continue; }
      const x = W - ((now - p.t) / WINDOW_MS) * W;
      const y = H - ((p.midi - lo) / (hi - lo)) * H;
      if (pen) g.lineTo(x, y); else { g.moveTo(x, y); pen = true; }
    }
    g.stroke();
  }
  requestAnimationFrame(draw);
}

$("create").addEventListener("click", () => create().catch((e) => { log("FEIL: " + e.message); $("create").disabled = false; }));
setInterval(() => { $("pps").textContent = packets; packets = 0; showStats(); }, 1000);
requestAnimationFrame(draw);
if (new URLSearchParams(location.search).has("auto")) create();
log("Klar. Trykk «Lag rom».");
