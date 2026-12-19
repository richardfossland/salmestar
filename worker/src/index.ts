// Cloudflare Worker for SalmeStar: ruter /api/* til rom (Durable Object per romkode).
// Statiske filer (storskjerm på /, mobil på /m/) serveres direkte av Workers static assets.
import { PROTOCOL_VERSION, type RoomCreated } from "@salmestar/protocol";
import { isValidRoomCode, randomRoomCode, randomToken } from "./codes";

export { Room } from "./room";

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;

    if (path === "/api/rooms") {
      if (request.method !== "POST") return json({ error: "methodNotAllowed" }, 405);
      return createRoom(env);
    }

    const m = /^\/api\/rooms\/([A-Za-z]+)\/(host|play)$/.exec(path);
    if (m) {
      if (request.method !== "GET") return json({ error: "methodNotAllowed" }, 405);
      const code = (m[1] ?? "").toUpperCase();
      if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
        return json({ error: "websocketRequired" }, 426);
      }
      // Ugyldig kode kan aldri finnes, så vi unngår å vekke et tomt objekt per tilfeldig streng.
      const stub = env.ROOM.get(env.ROOM.idFromName(isValidRoomCode(code) ? code : "!invalid"));
      return stub.fetch(request);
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
