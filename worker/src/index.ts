// Cloudflare Worker for SalmeStar: ruter /api/* til rom (Durable Object per romkode).
// Statiske filer (storskjerm på /, mobil på /m/) serveres av Workers static assets. Bare /api/* og
// navigasjon på /m/* (SPA-reserve) går gjennom denne koden; se `run_worker_first` i wrangler.jsonc.
import { PROTOCOL_VERSION, type RoomCreated, type ServerMessage } from "@salmestar/protocol";
import { isValidRoomCode, randomRoomCode, randomToken } from "./codes";

export { Room } from "./room";

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });

/**
 * Nettlesere sender alltid Origin på POST og WebSocket. Den må være vår egen (samme opprinnelse som
 * forespørselen), eller localhost/127.0.0.1 (utvikling). Uten Origin (curl, tester) slipper vi gjennom:
 * sjekken skal stoppe andre nettsteder som låner besøkendes nettleser, ikke autentisere klienter.
 */
export function originAllowed(request: Request): boolean {
  const origin = request.headers.get("Origin");
  if (origin === null) return true;
  if (origin === new URL(request.url).origin) return true;
  try {
    const host = new URL(origin).hostname;
    return host === "localhost" || host === "127.0.0.1" || host === "[::1]";
  } catch {
    return false;
  }
}

/** Valgfri ratebegrensning per IP. Uten binding (lokalt, tester) er den av. */
async function limited(binding: RateLimit | undefined, request: Request): Promise<boolean> {
  if (!binding) return false;
  const key = request.headers.get("CF-Connecting-IP") ?? "ukjent";
  const { success } = await binding.limit({ key });
  return !success;
}

/** Godtar oppgraderingen bare for å fortelle mobilen hvorfor den ikke slipper inn. */
function rejectedSocket(code: "tooMuchTraffic"): Response {
  const pair = new WebSocketPair();
  const server = pair[1];
  server.accept();
  server.send(JSON.stringify({ type: "rejected", code } satisfies ServerMessage));
  server.close(1008, code);
  return new Response(null, { status: 101, webSocket: pair[0] });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;

    if (path === "/api/rooms") {
      if (request.method !== "POST") return json({ error: "methodNotAllowed" }, 405);
      if (!originAllowed(request)) return json({ error: "forbiddenOrigin" }, 403);
      if (await limited(env.RL_ROOMS, request)) return json({ error: "tooManyRequests" }, 429);
      return createRoom(env);
    }

    const m = /^\/api\/rooms\/([A-Za-z]+)\/(host|play)$/.exec(path);
    if (m) {
      if (request.method !== "GET") return json({ error: "methodNotAllowed" }, 405);
      const code = (m[1] ?? "").toUpperCase();
      if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
        return json({ error: "websocketRequired" }, 426);
      }
      if (!originAllowed(request)) return json({ error: "forbiddenOrigin" }, 403);
      if (m[2] === "play" && (await limited(env.RL_JOIN, request))) return rejectedSocket("tooMuchTraffic");
      // Ugyldig kode kan aldri finnes, så vi unngår å vekke et tomt objekt per tilfeldig streng.
      const stub = env.ROOM.get(env.ROOM.idFromName(isValidRoomCode(code) ? code : "!invalid"));
      return stub.fetch(request);
    }

    // Mobilappen er én side. Navigasjon til en ukjent adresse under /m/ gir den, ikke vertsappen.
    if (path.startsWith("/m/") && env.ASSETS) {
      const res = await env.ASSETS.fetch(request);
      if (res.status === 404 && request.method === "GET" && (request.headers.get("Accept") ?? "").includes("text/html")) {
        return env.ASSETS.fetch(new Request(new URL("/m/", url), request));
      }
      return res;
    }

    return json({ error: "notFound" }, 404);
  },
} satisfies ExportedHandler<Env>;

async function createRoom(env: Env): Promise<Response> {
  for (let attempt = 0; attempt < 12; attempt++) {
    const code = randomRoomCode();
    const hostToken = randomToken();
    const stub = env.ROOM.get(env.ROOM.idFromName(code));
    const res = await stub.fetch(
      new Request("https://room/create", { method: "POST", body: JSON.stringify({ token: hostToken }) }),
    );
    if (res.status === 201) {
      const body: RoomCreated = { protocolVersion: PROTOCOL_VERSION, code, hostToken };
      return json(body, 201);
    }
    // 409: koden er i bruk (eller brukt før). Prøv en ny.
  }
  return json({ error: "noFreeCode" }, 503);
}
