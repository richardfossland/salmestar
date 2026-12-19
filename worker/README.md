# SalmeStar – Worker og relé (strøm G)

Én Cloudflare Worker som serverer de statiske byggene og slipper mobil og storskjerm til samme rom.

## Oppsett

| Sti | Hva |
| --- | --- |
| `/` | `apps/host/dist` (storskjerm) |
| `/m/` | `apps/phone/dist` (mobil, bygger med `base: "./"`) |
| `/spike/host.html`, `/spike/phone.html` | W0-testsidene (`worker/spike/`) |
| `POST /api/rooms` | Lager rom. Svar: `RoomCreated` |
| `GET /api/rooms/{code}/host?token=…` | WebSocket for verten (feil token gir 403) |
| `GET /api/rooms/{code}/play` | WebSocket for mobil |

`pnpm build` i `worker/` kjører `scripts/assemble.mjs`, som kopierer `apps/host/dist`, `apps/phone/dist` og `spike/` til `worker/public/` (ikke i git). Den bygger ikke appene; root-`pnpm build` bygger dem først (worker har dem som workspace-avhengigheter, så rekkefølgen blir riktig). Bare `/api/*` går gjennom Worker-koden (`run_worker_first`), resten serveres direkte av static assets.

## Rommet (`src/room.ts`)

- Durable Object med SQLite-lagring og WebSocket Hibernation. Navnet er romkoden.
- Lagrer bare vertstoken, `hostGoneAt` og `closed`. Tonehøyde lagres ikke og meldinger logges ikke.
- Mobil → vert: `RelayToHost::FromPlayer { conn, msg }`. Vert → mobil: `ToPlayer`, `ToAll`, `Kick`, `Close`.
- Verten kobler til: `Ready { code, conns }`, mobilene får `HostStatus { connected: true }`. Ny vertstilkobling erstatter den gamle (den gamle lukkes med kode 4000).
- Verten forsvinner: mobilene får `HostStatus { connected: false }`, og en alarm stenger rommet etter `HOST_GRACE_MS`. Også et rom der verten aldri kom stenges etter fristen. Stengt rom svarer `roomClosed` i ti minutter, deretter ryddes det helt bort.
- Mobilen avvises med `Rejected { code }` (og lukking med kode 1008): `roomNotFound`, `roomClosed`, `roomFull` (over `MAX_PLAYERS_PER_ROOM`), `wrongVersion` (join med feil `protocolVersion`), `kicked`, `tooMuchTraffic` (over `MAX_MESSAGE_BYTES` eller over 60 meldinger i sekundet).
- Join mens verten er borte når ikke fram. Mobilen får `HostStatus { connected: false }`, og når den blir `true` skal mobilen sende `Join` (på nytt).
- Reléet forstår bare meldingstypene `join`, `ping` og `frames` fra mobil. Alt annet droppes.

## Kommandoer

```bash
pnpm --filter @salmestar/worker test        # vitest + workerd (Miniflare)
pnpm --filter @salmestar/worker typecheck
pnpm --filter @salmestar/worker dev         # wrangler dev på http://localhost:8787
```

W0-test: åpne `http://localhost:8787/spike/host.html`, trykk «Lag rom», skann QR-koden (eller åpne lenken i en annen fane). På telefon kreves HTTPS for mikrofon (deploy til `*.workers.dev`), men «syntetisk tone» virker uten. `?auto` på vertssiden lager rom ved lasting; `?room=KODE&synth&auto` på mobilsiden starter uten klikk.

## Deploy (ikke gjort)

Se rapporten fra strøm G. Kort: Workers Free holder (Durable Objects med SQLite er med i gratisplanen), `wrangler login`, `pnpm build` i roten, så `pnpm --filter @salmestar/worker exec wrangler deploy`. Domenet `salmestar.sundaysuite.app` legges til som custom domain/route i `wrangler.jsonc` av koordinatoren.
