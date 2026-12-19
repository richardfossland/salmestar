import { SELF, env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { MAX_PLAYERS_PER_ROOM, PROTOCOL_VERSION, type ClientMessage, type RelayToHost, type RoomCreated, type ServerMessage } from "@salmestar/protocol";
import worker from "../src/index";

// Samme hjelpere som i relay.test.ts, kortere her.
class Sock {
  readonly msgs: unknown[] = [];
  closed: { code: number } | null = null;
  constructor(readonly ws: WebSocket) {
    ws.accept();
    ws.addEventListener("message", (e) => {
      this.msgs.push(e.data === "pong" ? "pong" : JSON.parse(e.data as string));
    });
    ws.addEventListener("close", (e) => {
      this.closed = { code: e.code };
    });
  }
  async until(pred: () => boolean, what: string) {
    const end = Date.now() + 3000;
    while (!pred()) {
      if (Date.now() > end) throw new Error(`Tidsavbrudd: ${what}. Fikk ${JSON.stringify(this.msgs)}`);
      await sleep(10);
    }
  }
  has(pred: (m: any) => boolean) {
    return this.msgs.some(pred);
  }
}
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const hostHeaders = (t: string) => ({ "Sec-WebSocket-Protocol": `salmestar, token.${t}` });

async function createRoom(headers: Record<string, string> = {}): Promise<RoomCreated> {
  const res = await SELF.fetch("https://t/api/rooms", { method: "POST", headers });
  expect(res.status).toBe(201);
  return res.json();
}
async function openHost(r: RoomCreated) {
  const res = await SELF.fetch(`https://t/api/rooms/${r.code}/host`, { headers: { Upgrade: "websocket", ...hostHeaders(r.hostToken) } });
  expect(res.status).toBe(101);
  return new Sock(res.webSocket!);
}
async function openPlayer(code: string) {
  const res = await SELF.fetch(`https://t/api/rooms/${code}/play`, { headers: { Upgrade: "websocket" } });
  expect(res.status).toBe(101);
  return new Sock(res.webSocket!);
}
const join: ClientMessage = { type: "join", protocolVersion: PROTOCOL_VERSION, name: "Ola", color: "#fff", avatar: "a", rejoin: null };

describe("Origin", () => {
  it("avviser fremmed Origin på POST, vert og mobil", async () => {
    const evil = { Origin: "https://evil.example" };
    expect((await SELF.fetch("https://t/api/rooms", { method: "POST", headers: evil })).status).toBe(403);
    const r = await createRoom();
    const up = { Upgrade: "websocket", ...evil };
    expect((await SELF.fetch(`https://t/api/rooms/${r.code}/play`, { headers: up })).status).toBe(403);
    expect((await SELF.fetch(`https://t/api/rooms/${r.code}/host`, { headers: { ...up, ...hostHeaders(r.hostToken) } })).status).toBe(403);
    expect((await SELF.fetch("https://t/api/rooms", { method: "POST", headers: { Origin: "not a url" } })).status).toBe(403);
  });

  it("godtar samme opprinnelse, localhost og manglende Origin", async () => {
    await createRoom({ Origin: "https://t" });
    await createRoom({ Origin: "http://localhost:5173" });
    await createRoom({ Origin: "http://127.0.0.1:8787" });
    await createRoom();
  });
});

describe("ratebegrensning", () => {
  const fake = (success: boolean, seen: string[] = []): RateLimit => ({
    limit: async ({ key }) => {
      seen.push(key);
      return { success };
    },
  });

  it("gir 429 på POST /api/rooms når grensen er nådd, med IP som nøkkel", async () => {
    const seen: string[] = [];
    const req = new Request("https://t/api/rooms", { method: "POST", headers: { "CF-Connecting-IP": "203.0.113.7" } });
    const res = await worker.fetch(req, { ...env, RL_ROOMS: fake(false, seen) });
    expect(res.status).toBe(429);
    expect(seen).toEqual(["203.0.113.7"]);
    const ok = await worker.fetch(new Request("https://t/api/rooms", { method: "POST" }), { ...env, RL_ROOMS: fake(true) });
    expect(ok.status).toBe(201);
  });

  it("avviser mobil med tooMuchTraffic når join-grensen er nådd", async () => {
    const r = await createRoom();
    const req = new Request(`https://t/api/rooms/${r.code}/play`, { headers: { Upgrade: "websocket" } });
    const res = await worker.fetch(req, { ...env, RL_JOIN: fake(false) });
    expect(res.status).toBe(101);
    const phone = new Sock(res.webSocket!);
    await phone.until(() => phone.has((m) => m.type === "rejected" && m.code === "tooMuchTraffic"), "tooMuchTraffic");
    // Vert påvirkes ikke av join-grensen
    const host = new Request(`https://t/api/rooms/${r.code}/host`, { headers: { Upgrade: "websocket", ...hostHeaders(r.hostToken) } });
    expect((await worker.fetch(host, { ...env, RL_JOIN: fake(false) })).status).toBe(101);
  });

  it("er av når bindingen mangler", async () => {
    const res = await worker.fetch(new Request("https://t/api/rooms", { method: "POST" }), { ...env, RL_ROOMS: undefined });
    expect(res.status).toBe(201);
  });
});

describe("keepalive og døde tilkoblinger", () => {
  it("svarer pong på ren tekst «ping»", async () => {
    const r = await createRoom();
    const phone = await openPlayer(r.code);
    phone.ws.send("ping");
    await phone.until(() => phone.has((m) => m === "pong"), "pong");
  });

  it("døde mobiler teller ikke mot maks, og verten får beskjed", async () => {
    const r = await createRoom();
    const host = await openHost(r);
    const dead: Sock[] = [];
    for (let i = 0; i < MAX_PLAYERS_PER_ROOM; i++) dead.push(await openPlayer(r.code));
    const full = await openPlayer(r.code);
    await full.until(() => full.has((m) => m.code === "roomFull"), "roomFull");

    await sleep(450); // lenger enn 300 ms uten et ord
    const fresh = await openPlayer(r.code);
    await fresh.until(() => fresh.has((m) => m.type === "hostStatus"), "ny mobil slapp inn");
    expect(fresh.has((m) => m.type === "rejected")).toBe(false);
    await host.until(() => host.msgs.filter((m: any) => m.type === "playerDisconnected").length === MAX_PLAYERS_PER_ROOM, "12 disconnect");
    await dead[0]!.until(() => dead[0]!.closed !== null, "død mobil lukket");
    expect(dead[0]!.closed!.code).toBe(1001);
  });

  it("mobil som sender ping holder seg i live", async () => {
    const r = await createRoom();
    const host = await openHost(r);
    const alive = await openPlayer(r.code);
    for (let i = 0; i < 8; i++) {
      alive.ws.send("ping");
      await sleep(100);
    }
    await openPlayer(r.code); // utløser opprydding
    expect(alive.closed).toBeNull();
    expect(host.has((m: RelayToHost) => m.type === "playerDisconnected")).toBe(false);
  });

  it("vert som har gått stille regnes som borte når en mobil kobler til", async () => {
    const r = await createRoom();
    const host = await openHost(r);
    const phone = await openPlayer(r.code);
    await phone.until(() => phone.has((m) => m.type === "hostStatus" && m.connected), "host til stede");
    // Mobilen holder seg i live med «ping»; verten sier ingenting.
    for (let i = 0; i < 5; i++) {
      phone.ws.send("ping");
      await sleep(100);
    }
    await openPlayer(r.code);
    await phone.until(() => phone.has((m) => m.type === "hostStatus" && !m.connected), "hostStatus false");
    await host.until(() => host.closed !== null, "vert lukket");
  });
});

describe("meldinger fra mobil", () => {
  it("videresender ikke ukjente typer eller feil form", async () => {
    const r = await createRoom();
    const host = await openHost(r);
    const phone = await openPlayer(r.code);
    await host.until(() => host.has((m: RelayToHost) => m.type === "playerConnected"), "connected");
    for (const bad of [
      { type: "toPlayer", conn: "x", msg: {} },
      { type: "ready", code: "AAAA", conns: [] },
      { type: "__proto__" },
      { type: 7 },
      { type: "frames" }, // mangler frames-liste
      { type: "ping", id: "ikke et tall" },
      { type: "join" }, // mangler protocolVersion
      [1, 2, 3],
      null,
    ]) phone.ws.send(JSON.stringify(bad));
    phone.ws.send(JSON.stringify(join));
    await host.until(() => host.has((m: RelayToHost) => m.type === "fromPlayer"), "join videresendt");
    expect(host.msgs.filter((m: any) => m.type === "fromPlayer")).toHaveLength(1);
  });
});

describe("SPA-reserve under /m/", () => {
  const assets = (calls: string[]): Fetcher =>
    ({
      fetch: async (input: RequestInfo | URL) => {
        const u = new URL(input instanceof Request ? input.url : String(input));
        calls.push(u.pathname);
        return u.pathname === "/m/" ? new Response("<html>mobil</html>") : new Response("nei", { status: 404 });
      },
    }) as unknown as Fetcher;

  it("gir mobilappen for ukjent navigasjon, men 404 for manglende filer", async () => {
    const calls: string[] = [];
    const nav = new Request("https://t/m/rom/ABCD", { headers: { Accept: "text/html,application/xhtml+xml" } });
    const res = await worker.fetch(nav, { ...env, ASSETS: assets(calls) });
    expect(res.status).toBe(200);
    expect(await res.text()).toContain("mobil");
    const file = await worker.fetch(new Request("https://t/m/app.js", { headers: { Accept: "*/*" } }), { ...env, ASSETS: assets([]) });
    expect(file.status).toBe(404);
  });
});

