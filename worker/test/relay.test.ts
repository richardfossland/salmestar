import { SELF, env, runDurableObjectAlarm } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import {
  MAX_MESSAGE_BYTES,
  MAX_PLAYERS_PER_ROOM,
  PROTOCOL_VERSION,
  ROOM_CODE_ALPHABET,
  ROOM_CODE_LEN,
  type ClientMessage,
  type HostToRelay,
  type RelayToHost,
  type RoomCreated,
  type ServerMessage,
} from "@salmestar/protocol";

// ---------- hjelpere ----------

class Sock {
  readonly msgs: unknown[] = [];
  closed: { code: number; reason: string } | null = null;
  private waiters: (() => void)[] = [];
  constructor(readonly ws: WebSocket) {
    ws.accept();
    ws.addEventListener("message", (e) => {
      const raw = e.data as string;
      // "pong" er keepalive-svaret (ren tekst), alt annet er JSON.
      this.msgs.push(raw === "pong" ? raw : JSON.parse(raw));
      this.wake();
    });
    ws.addEventListener("close", (e) => {
      this.closed = { code: e.code, reason: e.reason };
      this.wake();
    });
  }
  private wake() {
    for (const w of this.waiters.splice(0)) w();
  }
  async until(pred: () => boolean, what: string): Promise<void> {
    const deadline = Date.now() + 3000;
    while (!pred()) {
      if (Date.now() > deadline) throw new Error(`Tidsavbrudd: ${what}. Fikk ${JSON.stringify(this.msgs)}`);
      await new Promise<void>((r) => {
        this.waiters.push(r);
        setTimeout(r, 25);
      });
    }
  }
  /** Neste melding som ikke er forbrukt ennå. */
  private cursor = 0;
  async next<T>(): Promise<T> {
    await this.until(() => this.msgs.length > this.cursor, "venter på melding");
    return this.msgs[this.cursor++] as T;
  }
  send(m: unknown) {
    this.ws.send(typeof m === "string" ? m : JSON.stringify(m));
  }
  async waitClosed() {
    await this.until(() => this.closed !== null, "venter på lukking");
    return this.closed!;
  }
  async quiet(ms = 80) {
    await new Promise((r) => setTimeout(r, ms));
    return this.msgs.length - this.cursor;
  }
}

async function createRoom(): Promise<RoomCreated> {
  const res = await SELF.fetch("https://t/api/rooms", { method: "POST" });
  expect(res.status).toBe(201);
  return res.json();
}

async function open(path: string, headers: Record<string, string> = {}): Promise<Sock> {
  const res = await SELF.fetch(`https://t${path}`, { headers: { Upgrade: "websocket", ...headers } });
  expect(res.status).toBe(101);
  return new Sock(res.webSocket!);
}

const hostHeaders = (token: string) => ({ "Sec-WebSocket-Protocol": `salmestar, token.${token}` });
const openHost = (r: RoomCreated) => open(`/api/rooms/${r.code}/host`, hostHeaders(r.hostToken));
const openPlayer = (code: string) => open(`/api/rooms/${code}/play`);

const join = (name = "Ola"): ClientMessage => ({
  type: "join",
  protocolVersion: PROTOCOL_VERSION,
  name,
  color: "#fff",
  avatar: "a",
  rejoin: null,
});

/** Verten og én mobil, med oppstartsmeldingene lest. */
async function roomWithPlayer() {
  const room = await createRoom();
  const host = await openHost(room);
  expect((await host.next<RelayToHost>()).type).toBe("ready");
  const phone = await openPlayer(room.code);
  expect(await phone.next<ServerMessage>()).toEqual({ type: "hostStatus", connected: true });
  const pc = await host.next<RelayToHost & { type: "playerConnected" }>();
  expect(pc.type).toBe("playerConnected");
  return { room, host, phone, conn: pc.conn };
}

// ---------- tester ----------

describe("oppretting", () => {
  it("gir romkode fra alfabetet og hemmelig token", async () => {
    const r = await createRoom();
    expect(r.protocolVersion).toBe(PROTOCOL_VERSION);
    expect(r.code).toHaveLength(ROOM_CODE_LEN);
    for (const c of r.code) expect(ROOM_CODE_ALPHABET).toContain(c);
    expect(r.hostToken).toMatch(/^[0-9a-f]{64}$/);
    const r2 = await createRoom();
    expect(r2.hostToken).not.toBe(r.hostToken);
  });

  it("gir unike koder", async () => {
    const codes = new Set<string>();
    for (let i = 0; i < 40; i++) codes.add((await createRoom()).code);
    expect(codes.size).toBe(40);
  });

  it("krever POST og websocket", async () => {
    expect((await SELF.fetch("https://t/api/rooms")).status).toBe(405);
    const r = await createRoom();
    expect((await SELF.fetch(`https://t/api/rooms/${r.code}/play`)).status).toBe(426);
    expect((await SELF.fetch("https://t/api/ukjent")).status).toBe(404);
  });
});

describe("vert", () => {
  it("avviser feil og manglende token", async () => {
    const r = await createRoom();
    const up = { Upgrade: "websocket" };
    const get = (path: string, extra: Record<string, string> = {}) => SELF.fetch(`https://t${path}`, { headers: { ...up, ...extra } });
    expect((await get(`/api/rooms/${r.code}/host`, hostHeaders("feil"))).status).toBe(403);
    expect((await get(`/api/rooms/${r.code}/host`)).status).toBe(403);
    // Tokenet i URL-en gjelder ikke lenger
    expect((await get(`/api/rooms/${r.code}/host?token=${r.hostToken}`)).status).toBe(403);
    expect((await get(`/api/rooms/${r.code}/host?token=${r.hostToken}`, { "Sec-WebSocket-Protocol": "salmestar" })).status).toBe(403);
    // Riktig token uten at "salmestar" er med
    expect((await get(`/api/rooms/${r.code}/host`, { "Sec-WebSocket-Protocol": `token.${r.hostToken}` })).status).toBe(403);
    expect((await get(`/api/rooms/ZZZZ/host`, hostHeaders(r.hostToken))).status).toBe(403);
  });

  it("godtar token i under-protokollen og ekko-er salmestar (uten tokenet)", async () => {
    const r = await createRoom();
    const res = await SELF.fetch(`https://t/api/rooms/${r.code}/host`, { headers: { Upgrade: "websocket", ...hostHeaders(r.hostToken) } });
    expect(res.status).toBe(101);
    expect(res.headers.get("Sec-WebSocket-Protocol")).toBe("salmestar");
    res.webSocket!.accept();
  });

  it("får Ready med koden og tom liste", async () => {
    const r = await createRoom();
    const host = await openHost(r);
    expect(await host.next()).toEqual({ type: "ready", code: r.code, conns: [] });
  });

  it("ny vertstilkobling erstatter den gamle og får Ready med mobilene", async () => {
    const { room, host, phone, conn } = await roomWithPlayer();
    const host2 = await openHost(room);
    expect(await host2.next()).toEqual({ type: "ready", code: room.code, conns: [conn] });
    expect((await host.waitClosed()).code).toBe(4000);
    // Mobilen ser ikke at verten var borte, siden den nye kom først.
    host2.send({ type: "toAll", msg: { type: "state", screen: { screen: "lobby" } } } satisfies HostToRelay);
    await phone.until(() => phone.msgs.some((m) => (m as ServerMessage).type === "state"), "state til mobil");
  });
});

describe("mobil", () => {
  it("sender hostStatus false når verten ikke er koblet", async () => {
    const r = await createRoom();
    const phone = await openPlayer(r.code);
    expect(await phone.next()).toEqual({ type: "hostStatus", connected: false });
  });

  it("avvises med roomNotFound for ukjent kode", async () => {
    const phone = await openPlayer("QQQQ");
    expect(await phone.next()).toEqual({ type: "rejected", code: "roomNotFound" });
    expect((await phone.waitClosed()).code).toBe(1008);
    const bad = await openPlayer("ab");
    expect(await bad.next()).toEqual({ type: "rejected", code: "roomNotFound" });
  });

  it("godtar små bokstaver i koden", async () => {
    const r = await createRoom();
    const phone = await openPlayer(r.code.toLowerCase());
    expect(((await phone.next()) as ServerMessage).type).toBe("hostStatus");
  });

  it("avvises med wrongVersion for gammel protokoll", async () => {
    const { phone } = await roomWithPlayer();
    phone.send({ ...join(), protocolVersion: 1 });
    expect(await phone.next()).toEqual({ type: "rejected", code: "wrongVersion" });
  });
});

describe("ruting", () => {
  it("mobil → bare vert, med conn", async () => {
    const { room, host, phone, conn } = await roomWithPlayer();
    const phone2 = await openPlayer(room.code);
    await phone2.next(); // hostStatus
    await host.next(); // playerConnected for mobil 2

    const frames: ClientMessage = {
      type: "frames",
      frames: [{ playerId: "p1", t: 1.5, midi: 60.2, clarity: 0.9, rms: 0.1 }],
    };
    phone.send(join());
    phone.send({ type: "ping", id: 7, clientSent: 12 });
    phone.send(frames);
    expect(await host.next()).toEqual({ type: "fromPlayer", conn, msg: join() });
    expect(await host.next()).toEqual({ type: "fromPlayer", conn, msg: { type: "ping", id: 7, clientSent: 12 } });
    expect(await host.next()).toEqual({ type: "fromPlayer", conn, msg: frames });
    expect(await phone2.quiet()).toBe(0); // andre mobiler ser ingenting
    expect(await phone.quiet()).toBe(0);
  });

  it("vert → riktig mobil og alle", async () => {
    const { room, host, phone, conn } = await roomWithPlayer();
    const phone2 = await openPlayer(room.code);
    await phone2.next();
    const conn2 = ((await host.next()) as { conn: string }).conn;

    host.send({ type: "toPlayer", conn, msg: { type: "pong", id: 1, clientSent: 5, hostTime: 99 } } satisfies HostToRelay);
    expect(await phone.next()).toEqual({ type: "pong", id: 1, clientSent: 5, hostTime: 99 });
    expect(await phone2.quiet()).toBe(0);

    host.send({ type: "toAll", msg: { type: "state", screen: { screen: "lobby" } } } satisfies HostToRelay);
    expect(await phone.next()).toEqual({ type: "state", screen: { screen: "lobby" } });
    expect(await phone2.next()).toEqual({ type: "state", screen: { screen: "lobby" } });
    expect(conn2).not.toBe(conn);
  });

  it("melder PlayerDisconnected, også ved kick", async () => {
    const { room, host, phone, conn } = await roomWithPlayer();
    phone.ws.close(1000, "ha det");
    expect(await host.next()).toEqual({ type: "playerDisconnected", conn });

    const phone2 = await openPlayer(room.code);
    await phone2.next();
    const c2 = ((await host.next()) as { conn: string }).conn;
    host.send({ type: "kick", conn: c2 } satisfies HostToRelay);
    expect(await phone2.next()).toEqual({ type: "rejected", code: "kicked" });
    expect(await host.next()).toEqual({ type: "playerDisconnected", conn: c2 });
    await host.quiet(); // ikke meldt to ganger
    expect(host.msgs.length).toBe(host["cursor"]);
  });

  it("mobil som kobler til på nytt får ny conn, og vert får beskjed", async () => {
    const { room, host, phone, conn } = await roomWithPlayer();
    phone.ws.close(1000);
    await host.next(); // disconnected
    const again = await openPlayer(room.code);
    await again.next();
    const pc = (await host.next()) as { type: string; conn: string };
    expect(pc.type).toBe("playerConnected");
    expect(pc.conn).not.toBe(conn);
    again.send(join());
    expect(((await host.next()) as { msg: ClientMessage }).msg).toEqual(join());
  });
});

describe("vert borte", () => {
  it("mobilene får hostStatus false og true", async () => {
    const { room, host, phone } = await roomWithPlayer();
    host.ws.close(1000);
    expect(await phone.next()).toEqual({ type: "hostStatus", connected: false });
    const host2 = await openHost(room);
    await host2.next();
    expect(await phone.next()).toEqual({ type: "hostStatus", connected: true });
  });

  it("rommet står åpent før fristen og stenges etter den", async () => {
    const { room, host, phone } = await roomWithPlayer();
    host.ws.close(1000);
    await phone.next(); // hostStatus false

    const stub = env.ROOM.get(env.ROOM.idFromName(room.code));
    await runDurableObjectAlarm(stub); // fristen (50 ms) er ikke ute
    expect(await phone.quiet(20)).toBe(0);
    expect(phone.closed).toBeNull();

    // Alarmen går av av seg selv når fristen er ute.
    expect(await phone.next()).toEqual({ type: "rejected", code: "roomClosed" });

    // Etter stengingen: ny mobil får roomClosed og verten slipper ikke inn
    const late = await openPlayer(room.code);
    expect(await late.next()).toEqual({ type: "rejected", code: "roomClosed" });
    const h = await SELF.fetch(`https://t/api/rooms/${room.code}/host`, { headers: { Upgrade: "websocket", ...hostHeaders(room.hostToken) } });
    expect(h.status).toBe(403);
  });

  it("vert som kommer tilbake i tide stopper stengingen", async () => {
    const { room, host, phone } = await roomWithPlayer();
    host.ws.close(1000);
    await phone.next();
    const host2 = await openHost(room);
    await host2.next();
    await new Promise((r) => setTimeout(r, 80));
    const stub = env.ROOM.get(env.ROOM.idFromName(room.code));
    await runDurableObjectAlarm(stub);
    const late = await openPlayer(room.code);
    expect(((await late.next()) as ServerMessage).type).toBe("hostStatus");
  });

  it("rom der verten aldri kom stenges også", async () => {
    const room = await createRoom();
    // Vent til fristen (50 ms) og alarmen er gått.
    let phone = await openPlayer(room.code);
    for (let i = 0; i < 40; i++) {
      const m = (await phone.next()) as ServerMessage;
      if (m.type === "rejected") break;
      await new Promise((r) => setTimeout(r, 25));
      phone = await openPlayer(room.code);
    }
    expect(phone.msgs).toContainEqual({ type: "rejected", code: "roomClosed" });
  });

  it("Close fra vert stenger rommet for mobilene", async () => {
    const { host, phone } = await roomWithPlayer();
    host.send({ type: "close" } satisfies HostToRelay);
    expect(await phone.next()).toEqual({ type: "rejected", code: "roomClosed" });
    expect((await host.waitClosed()).code).toBe(1000);
  });
});

describe("grenser", () => {
  it("avviser mobil nummer 13 med roomFull", async () => {
    const room = await createRoom();
    const host = await openHost(room);
    await host.next();
    const phones: Sock[] = [];
    for (let i = 0; i < MAX_PLAYERS_PER_ROOM; i++) {
      const p = await openPlayer(room.code);
      expect(((await p.next()) as ServerMessage).type).toBe("hostStatus");
      phones.push(p);
    }
    const extra = await openPlayer(room.code);
    expect(await extra.next()).toEqual({ type: "rejected", code: "roomFull" });
    // Den som går ut gir plass igjen
    phones[0]!.ws.close(1000);
    await host.until(() => host.msgs.some((m) => (m as RelayToHost).type === "playerDisconnected"), "disconnect");
    const retry = await openPlayer(room.code);
    expect(((await retry.next()) as ServerMessage).type).toBe("hostStatus");
  });

  it("avviser for stor melding med tooMuchTraffic", async () => {
    const { phone, host } = await roomWithPlayer();
    phone.send(JSON.stringify({ type: "frames", frames: [], pad: "x".repeat(MAX_MESSAGE_BYTES) }));
    expect(await phone.next()).toEqual({ type: "rejected", code: "tooMuchTraffic" });
    expect((await phone.waitClosed()).code).toBe(1008);
    expect(((await host.next()) as RelayToHost).type).toBe("playerDisconnected");
  });

  it("godtar en melding rett under grensen", async () => {
    const { phone, host } = await roomWithPlayer();
    const pad = "x".repeat(MAX_MESSAGE_BYTES - 200);
    phone.send(JSON.stringify({ type: "ping", id: 1, clientSent: 1, pad }));
    expect(((await host.next()) as RelayToHost).type).toBe("fromPlayer");
  });

  it("ratebegrenser en mobil som flommer", async () => {
    const { phone, host } = await roomWithPlayer();
    for (let i = 0; i < 200; i++) phone.send({ type: "ping", id: i, clientSent: i });
    expect(await phone.next()).toEqual({ type: "rejected", code: "tooMuchTraffic" });
    await host.until(() => host.msgs.some((m) => (m as RelayToHost).type === "playerDisconnected"), "disconnect");
  });

  it("ignorerer søppel og ukjente meldingstyper", async () => {
    const { phone, host } = await roomWithPlayer();
    phone.send("ikke json");
    phone.send({ type: "toAll", msg: { type: "state", screen: { screen: "lobby" } } }); // forsøk på å late som vert
    phone.send({ type: "ping", id: 1, clientSent: 1 });
    expect(((await host.next()) as { msg: ClientMessage }).msg.type).toBe("ping");
    expect(await host.quiet()).toBe(0);
  });
});
