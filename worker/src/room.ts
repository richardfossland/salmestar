// Ett rom = én Durable Object (navn = romkoden), WebSocket Hibernation API.
// Lagrer bare vertstoken og om verten har vært borte (ingen tonehøyde, ingen logging av meldinger).
import { DurableObject } from "cloudflare:workers";
import {
  HOST_GRACE_MS,
  MAX_MESSAGE_BYTES,
  MAX_PLAYERS_PER_ROOM,
  PROTOCOL_VERSION,
  type ClientMessage,
  type HostToRelay,
  type RejectCode,
  type RelayToHost,
  type ServerMessage,
} from "@salmestar/protocol";
import { isValidRoomCode, randomConnId, tokensEqual } from "./codes";

/** Mobiler som sender oftere enn dette (meldinger per sekund) blir avvist med tooMuchTraffic. */
const DEFAULT_RATE_PER_SEC = 60;
/** Når et lukket rom ryddes helt bort (ms). Så lenge svarer det roomClosed. */
const CLOSED_KEEP_MS = 10 * 60 * 1000;

type Attachment = { role: "host" } | { role: "player"; conn: string; gone?: true };

const TYPES_FROM_PLAYER = new Set(["join", "ping", "frames"]);

export class Room extends DurableObject<Env> {
  /** Ratebegrensning per tilkobling. Nullstilles av dvale, og det er greit. */
  private windows = new WeakMap<WebSocket, { start: number; count: number }>();

  // ---------- HTTP ----------

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/create" && request.method === "POST") return this.create(request);

    const m = /^\/api\/rooms\/([A-Za-z]+)\/(host|play)$/.exec(url.pathname);
    if (!m) return new Response("not found", { status: 404 });
    const code = (m[1] ?? "").toUpperCase();
    const role = m[2];

    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return new Response("websocket required", { status: 426 });
    }

    const kv = this.ctx.storage.kv;
    const token = kv.get<string>("token");
    const closed = kv.get<boolean>("closed") === true;

    if (role === "host") {
      // Feil token avvises før oppgradering, uten å røpe om rommet finnes.
      const given = url.searchParams.get("token") ?? "";
      if (!isValidRoomCode(code) || !token || closed || !tokensEqual(given, token)) {
        return new Response("forbidden", { status: 403 });
      }
      return this.acceptHost(code);
    }
    return this.acceptPlayer(closed ? "roomClosed" : token === undefined ? "roomNotFound" : null);
  }

  private async create(request: Request): Promise<Response> {
    const kv = this.ctx.storage.kv;
    if (kv.get("token") !== undefined || kv.get("closed") === true) return new Response("taken", { status: 409 });
    const { token } = (await request.json()) as { token: string };
    kv.put("token", token);
    // Verten regnes som borte til den kobler til første gang.
    await this.markHostGone();
    return new Response("created", { status: 201 });
  }

  // ---------- Tilkoblinger ----------

  private acceptHost(code: string): Response {
    // Én vert om gangen: en ny tilkobling erstatter den gamle.
    for (const old of this.ctx.getWebSockets("host")) {
      try {
        old.close(4000, "replaced");
      } catch {
        /* allerede lukket */
      }
    }
    const pair = new WebSocketPair();
    const [client, server] = [pair[0], pair[1]];
    server.serializeAttachment({ role: "host" } satisfies Attachment);
    // Gamle verts-sockets er lukket over, men kan fortsatt stå i listen til lukkingen er ferdig.
    this.ctx.acceptWebSocket(server, ["host"]);

    this.ctx.storage.kv.delete("hostGoneAt");
    void this.ctx.storage.deleteAlarm();

    const conns = this.playerSockets().map(([, conn]) => conn);
    this.sendToHost(server, { type: "ready", code, conns });
    this.broadcastPlayers({ type: "hostStatus", connected: true });
    return new Response(null, { status: 101, webSocket: client });
  }

  private acceptPlayer(early: RejectCode | null): Response {
    const pair = new WebSocketPair();
    const [client, server] = [pair[0], pair[1]];

    let reject: RejectCode | null = early;
    if (!reject && this.playerSockets().length >= MAX_PLAYERS_PER_ROOM) reject = "roomFull";
    if (reject) {
      // Vi må godta oppgraderingen for at mobilen skal få se koden.
      server.accept();
      server.send(JSON.stringify({ type: "rejected", code: reject } satisfies ServerMessage));
      server.close(1008, reject);
      return new Response(null, { status: 101, webSocket: client });
    }

    const conn = randomConnId();
    server.serializeAttachment({ role: "player", conn } satisfies Attachment);
    this.ctx.acceptWebSocket(server, [`p:${conn}`]);
    server.send(JSON.stringify({ type: "hostStatus", connected: this.hostSocket() !== null } satisfies ServerMessage));
    this.notifyHost({ type: "playerConnected", conn });
    return new Response(null, { status: 101, webSocket: client });
  }

  // ---------- Hibernation-handlere ----------

  async webSocketMessage(ws: WebSocket, data: string | ArrayBuffer): Promise<void> {
    const att = ws.deserializeAttachment() as Attachment | null;
    if (!att) return;

    const size = typeof data === "string" ? new TextEncoder().encode(data).byteLength : data.byteLength;
    if (size > MAX_MESSAGE_BYTES) return this.tooMuchTraffic(ws, att);
    if (typeof data !== "string") return; // vi snakker bare JSON-tekst

    if (att.role === "host") return this.fromHost(data);

    if (!this.withinRate(ws)) return this.tooMuchTraffic(ws, att);
    let msg: ClientMessage;
    try {
      msg = JSON.parse(data) as ClientMessage;
    } catch {
      return;
    }
    if (!msg || typeof msg !== "object" || !TYPES_FROM_PLAYER.has(msg.type)) return;
    if (msg.type === "join" && msg.protocolVersion !== PROTOCOL_VERSION) {
      this.reject(ws, "wrongVersion");
      return;
    }
    this.notifyHost({ type: "fromPlayer", conn: att.conn, msg });
  }

  async webSocketClose(ws: WebSocket, code: number, reason: string): Promise<void> {
    try {
      ws.close(code === 1005 || code === 1006 ? 1000 : code, reason);
    } catch {
      /* allerede lukket */
    }
    await this.afterDisconnect(ws);
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    try {
      ws.close(1011, "error");
    } catch {
      /* allerede lukket */
    }
    await this.afterDisconnect(ws);
  }

  private async afterDisconnect(ws: WebSocket): Promise<void> {
    const att = ws.deserializeAttachment() as Attachment | null;
    if (!att) return;
    if (att.role === "player") {
      if (!att.gone) this.notifyHost({ type: "playerDisconnected", conn: att.conn });
      return;
    }
    // Verts-socket: er det en annen (nyere) vert igjen, skjer det ingenting.
    if (this.hostSocket(ws) !== null) return;
    if (this.ctx.storage.kv.get("closed") === true) return;
    await this.markHostGone();
    this.broadcastPlayers({ type: "hostStatus", connected: false });
  }

  // ---------- Vert → mobiler ----------

  private fromHost(raw: string): void {
    let msg: HostToRelay;
    try {
      msg = JSON.parse(raw) as HostToRelay;
    } catch {
      return;
    }
    if (!msg || typeof msg !== "object") return;
    switch (msg.type) {
      case "toPlayer": {
        const target = this.ctx.getWebSockets(`p:${msg.conn}`)[0];
        if (target) this.sendJson(target, msg.msg);
        break;
      }
      case "toAll":
        this.broadcastPlayers(msg.msg);
        break;
      case "kick": {
        const target = this.ctx.getWebSockets(`p:${msg.conn}`)[0];
        if (target) this.reject(target, "kicked");
        break;
      }
      case "close":
        void this.closeRoom();
        break;
    }
  }

  // ---------- Frist for borte vert ----------

  private graceMs(): number {
    const o = this.env.HOST_GRACE_MS_OVERRIDE;
    return o !== undefined ? Number(o) : HOST_GRACE_MS;
  }

  private async markHostGone(): Promise<void> {
    const kv = this.ctx.storage.kv;
    if (kv.get<number>("hostGoneAt") === undefined) kv.put("hostGoneAt", Date.now());
    await this.ctx.storage.setAlarm(kv.get<number>("hostGoneAt")! + this.graceMs());
  }

  async alarm(): Promise<void> {
    const kv = this.ctx.storage.kv;
    if (kv.get("closed") === true) {
      // Etter oppbevaringstiden ryddes rommet helt bort, så koden kan brukes igjen.
      await this.ctx.storage.deleteAll();
      return;
    }
    const goneAt = kv.get<number>("hostGoneAt");
    if (goneAt === undefined || this.hostSocket() !== null) return;
    const due = goneAt + this.graceMs();
    if (Date.now() < due) {
      await this.ctx.storage.setAlarm(due);
      return;
    }
    await this.closeRoom();
  }

  private async closeRoom(): Promise<void> {
    const kv = this.ctx.storage.kv;
    kv.put("closed", true);
    kv.delete("token");
    kv.delete("hostGoneAt");
    for (const ws of this.ctx.getWebSockets()) {
      const att = ws.deserializeAttachment() as Attachment | null;
      if (att?.role === "player") this.reject(ws, "roomClosed");
      else {
        try {
          ws.close(1000, "closed");
        } catch {
          /* allerede lukket */
        }
      }
    }
    await this.ctx.storage.setAlarm(Date.now() + CLOSED_KEEP_MS);
  }

  // ---------- Hjelpere ----------

  private hostSocket(except?: WebSocket): WebSocket | null {
    for (const ws of this.ctx.getWebSockets("host")) {
      if (ws !== except && ws.readyState === WebSocket.OPEN) return ws;
    }
    return null;
  }

  private playerSockets(): [WebSocket, string][] {
    const out: [WebSocket, string][] = [];
    for (const ws of this.ctx.getWebSockets()) {
      const att = ws.deserializeAttachment() as Attachment | null;
      if (att?.role === "player" && ws.readyState === WebSocket.OPEN) out.push([ws, att.conn]);
    }
    return out;
  }

  private broadcastPlayers(msg: ServerMessage): void {
    const raw = JSON.stringify(msg);
    for (const [ws] of this.playerSockets()) {
      try {
        ws.send(raw);
      } catch {
        /* mobilen er på vei ut */
      }
    }
  }

  private notifyHost(msg: RelayToHost): void {
    const host = this.hostSocket();
    if (host) this.sendToHost(host, msg);
  }

  private sendToHost(ws: WebSocket, msg: RelayToHost): void {
    try {
      ws.send(JSON.stringify(msg));
    } catch {
      /* verten er på vei ut */
    }
  }

  private sendJson(ws: WebSocket, msg: ServerMessage): void {
    try {
      ws.send(JSON.stringify(msg));
    } catch {
      /* ignorer */
    }
  }

  private reject(ws: WebSocket, code: RejectCode): void {
    this.sendJson(ws, { type: "rejected", code });
    try {
      ws.close(1008, code);
    } catch {
      /* allerede lukket */
    }
    // Vi varsler verten selv og merker tilkoblingen, så den ikke meldes borte to ganger.
    const att = ws.deserializeAttachment() as Attachment | null;
    if (att?.role === "player" && !att.gone) {
      ws.serializeAttachment({ ...att, gone: true });
      this.notifyHost({ type: "playerDisconnected", conn: att.conn });
    }
  }

  private tooMuchTraffic(ws: WebSocket, att: Attachment): void {
    if (att.role === "player") this.reject(ws, "tooMuchTraffic");
    else {
      try {
        ws.close(1009, "message too big");
      } catch {
        /* allerede lukket */
      }
    }
  }

  private withinRate(ws: WebSocket): boolean {
    const limit = this.env.RATE_LIMIT_OVERRIDE ? Number(this.env.RATE_LIMIT_OVERRIDE) : DEFAULT_RATE_PER_SEC;
    const now = Date.now();
    let w = this.windows.get(ws);
    if (!w || now - w.start >= 1000) {
      w = { start: now, count: 0 };
      this.windows.set(ws, w);
    }
    w.count++;
    return w.count <= limit;
  }
}
