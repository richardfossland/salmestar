# Arbeidsstrømmer og agentbriefer

Koordinatoren (hovedsessionen) eier `crates/salmestar-protocol`, `CLAUDE.md`, `docs/`, rotfilene og all merging.
Hver arbeidsstrøm kjører som egen session i egen worktree på egen gren (`ws/<bokstav>-<navn>`), på Sonnet.
Etter hver bølge tar én Opus-review alt samlet, deretter merger koordinatoren.

**Felles regler for alle strømmer**

- Les `CLAUDE.md`, «Web-app først» og «Endringer 19. des.» i `docs/PLAN.md` først.
- Rør bare filene strømmen din eier (tabellene under). Trenger du en endring i protokollen eller i en annens filer, stopp og beskriv endringen i rapporten.
- `src-tauri/src/lib.rs`: legg bare til din egen `mod`-linje og dine kommandoer i `generate_handler!`. Hold resten i egen modul.
- Kopierer du kode fra Encore, OpenStar eller AllKaraoke, sjekk lisensen for akkurat den fila. Legg en kildekommentar øverst og en rad i `THIRD_PARTY_NOTICES.md`. Aldri GPL.
- Grønt før commit: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm test`, `pnpm typecheck`, `pnpm build`.
- Små commits med norsk beskrivelse. Ikke push og ikke merge. Avslutt med en rapport: hva er gjort, hva er testet, hva er ikke testet, og åpne spørsmål.

**Kilder** (klon selv ved behov, les koden, ikke kjør den):

- Encore (MIT): https://github.com/lagmoellertim/encore. Kjernen er allerede i `crates/encore-core`, commit i `UPSTREAM`.
- OpenStar (Apache-2.0): https://github.com/Marcowich0/OpenStar. Se `docs/adr/` og `crates/detector-wasm`, `crates/capture-clock`.
- AllKaraoke (MIT, men `yin*`-filene er GPL): https://github.com/Asvarox/allkaraoke
- UltraStar-formatet: https://github.com/UltraStar-Deluxe/format

---

## Bølge 1 (starter nå, fire strømmer samtidig)

### A – Fase 0: mobilmikrofon over lokalt nett

| | |
| --- | --- |
| Eier | `spike/phone-mic/` (frittstående Cargo-prosjekt, **ikke** medlem av workspace; `exclude = ["spike"]` står allerede i rot-`Cargo.toml`) |
| Mål | Finne ut hvilken transport som virker på iPhone (Safari) og Android (Chrome) uten internett |

Lag en frittstående Rust-binær (axum 0.8, rustls, rcgen, qrcode) som:

1. Genererer et selvsignert sertifikat for maskinens LAN-IP ved første oppstart og lagrer det. Kan også laste et ekte sertifikat fra fil (`--cert`, `--key`) for transport (c).
2. Serverer HTTPS på 7443 og en hjelpeside på `http://<ip>:7080` som forklarer sertifikatvarselet og lenker videre.
3. Serverer en testside som ber om mikrofontilgang, kjører tonehøyde (pitchy, 0BSD) i en AudioWorklet og viser tone (f.eks. «A4 +12 cent») og volum.
4. Sender `PitchFrame`-pakker (form som i `crates/salmestar-protocol`) med to transporter som kan velges på siden:
   - (a) WebSocket (`wss://`)
   - (b) `fetch`-POST for frames og Server-Sent Events tilbake
5. Måler klokkeforskjell og rundtur med ping/pong (median av 10). Logger mottakstid og beregnet forsinkelse per pakke. Viser resultatet på siden og i terminalen.
6. Skriver ut QR-kode til hjelpesiden i terminalen.
7. Logger tydelig når en transport feiler (f.eks. wss-feil på iPhone), så Richard kan rapportere uten utviklerverktøy.

Lag `spike/phone-mic/README.md` med en steg-for-steg testprosedyre for Richard og en tabell han fyller ut: enhet × nett (skole, kirke, reiseruter) × transport → virker, forsinkelse og merknad. Ta med fremgangsmåten for transport (c): DNS-01-sertifikat for et underdomene av sundaysuite.app, og at reiseruteren peker navnet til PC-en.

**Ferdig når:** binæren kjører, testsiden virker i Chrome på samme Mac (localhost) med begge transporter, og README er klar. **Stopp der.** Testing på telefoner gjør Richard.

### B – SalmeStar-regler oppå encore-core

| | |
| --- | --- |
| Eier | `crates/salmestar-core/`, `songs-dev/`, `crates/encore-core/` (bare hvis helt nødvendig, med `PATCHES.md`) |
| Mål | En poengøkt som tar `PitchFrame`-er inn og gir `HostEvent`-er ut, med SalmeStar sine regler |

1. **Kartlegg** hvordan `encore-core::ScoreCalculator` og `PitchPipeline` gir poeng, og sammenlign med «Lydmotor, tonehøyde og poengberegning» i PLAN.md (9 000 notepoeng og 1 000 linjebonus, gylne noter teller dobbelt, rap krever bare stemme, frie noter gir 0, 80 ms slingringsmonn, combo over 80 %). Skriv forskjellene i `crates/salmestar-core/SCORING.md` og velg for hver: godta Encores regel, eller legg SalmeStar-regelen oppå. Godta Encores regel når den er like god. Målet er et morsomt spill, ikke regelrytteri.
2. `ScoringSession`: én per runde, med spillere, `Lane`-er og vanskelighetsgrad. Tar `PitchFrame` inn og trekker fra spillerens `latency_ms`. Gir `HostEvent::Pitch`, `Score`, `LineRated` og `Finished` ut. Ren logikk uten I/O og uten tråder, så alt kan testes.
3. Vanskelighetsgrad: Lett ±2, Middels ±1, Vanskelig ±0,5 halvtone. Encores `match_pitch` bruker hele halvtoner, så finn den minst inngripende løsningen.
4. Allsang: per ramme brukes beste treff blant alle mikrofoner, med felles poengsum (menighetsmåler).
5. Titler: les `content/titles.nb.json` (via `include_str!` eller sti) og regn tittel ut fra poeng.
6. `salmestar.json`: typer, lesing og validering. Rettighetsfeltene er påkrevd, og `license` er `free` eller `licensed`.
7. `SongView` fra encore `Song` (UltraStar-tone + 60 = MIDI).
8. **Testsanger:** lag 3 syntetiske sanger i `songs-dev/` (skala, duett med P1/P2, en med gylne, frie og rap-noter og BPM-skifte). Hver får `song.txt`, `audio.ogg` eller `.wav` (enkel synth av melodien, laget av et skript eller en `examples/`-binær du skriver) og `salmestar.json`. Ingen ekte salmer her.

**Ferdig når:** `cargo test -p salmestar-core` er grønn, med tester som viser at:
- falsk sanger med treffsikkerhet 1,0 gir minst 9 500 poeng
- treffsikkerhet 0 gir under 2 000 poeng
- oktav −12 gir samme poeng som 0
- en duett kan scores med to spillere
- allsang med én god og én dårlig mikrofon gir minst like mye som den gode alene

### C – Storskjerm: notebjelker og tekst i PixiJS

| | |
| --- | --- |
| Eier | `apps/host/` |
| Mål | Spillskjermen tegner en sang og 1–4 spillere jevnt i 60 fps, bare fra `HostEvent`-er |

1. En `GameFeed`-abstraksjon i `apps/host/src/feed/` som leverer `HostEvent` (typer fra `@salmestar/protocol`). To kilder:
   - `tauriFeed` lytter på `HOST_EVENT` med `@tauri-apps/api/event`
   - `fakeFeed` spiller av en `SongView` med egen klokke og lager `Pitch`/`Score`/`LineRated` (enkel falsk sanger i TS), så skjermen kan utvikles i nettleser med `pnpm --filter @salmestar/host dev` uten Rust
2. PixiJS-scene: notebjelker per spiller (rullende, notehøyde etter MIDI, oktav allerede flyttet av Rust), truffet del lyser opp, gylne noter skiller seg ut, frie noter er stiplet. Tonekurve for hver spiller.
3. Tekstlinje med markør som følger stavelsene, og neste linje under.
4. Spillerfelt med navn, farge, avatarplass, poeng og combo.
5. Hold design enkelt men ryddig (kirkeglassfarger fra `style.css`). Glassmaleri-segmenter, temaer og kommentatorfigur er bølge 2 (H). Lag scenen slik at bakgrunn og notebjelke-stil kan byttes senere.
6. Vitest for ren logikk (tid → posisjon, hvilken linje som vises, stavelsesmarkør).

**Ferdig når:** `fakeFeed` med en duett og 4 spillere kjører jevnt i nettleser, og `tauriFeed` er koblet (uten at Rust sender noe ennå). Ta skjermbilder.

### D – Lyd i Rust: avspilling, mikrofon og klokke

| | |
| --- | --- |
| Eier | `src-tauri/src/audio/`, egne avhengigheter i `src-tauri/Cargo.toml` |
| Mål | Rust spiller av sangen, er hovedklokka og leverer `PitchFrame`-er fra vertens mikrofoner |

1. Avspilling: dekod ogg, mp3 og wav med symphonia, og spill av med cpal. Start, pause, stopp og søk. Sangposisjonen regnes fra antall avspilte samples og den rapporterte utgangsforsinkelsen. Dette er **hovedklokka**. Se `encore-audio/src/playback.rs` og `engine.rs` i Encore (MIT), og ta bare det vi trenger.
2. Inngang: list enheter og kanaler. Åpne én enhet og trekk ut valgt kanal (1–N). Kjør `encore_core::PitchDetector` (2048-vindu, ca. 20 ms hopp) og lag `PitchFrame` med `t` i sangklokka. Se `encore-audio/src/input.rs` og `input/capture.rs`.
3. Klokkekobling: koble cpal-tidsstempler for inngang og utgang til sangklokka. Skriv tester med simulerte tidsstempler.
4. Tauri-kommandoer: `audio_list_inputs`, `audio_load_song(path)`, `audio_play`, `audio_pause`, `audio_stop`, `audio_seek(ms)`. Send `HostEvent::Tick` ca. 60 ganger i sekundet.
5. Frames går ut på en kanal (`crossbeam` eller `tokio::mpsc`) som koordinatoren kobler til `ScoringSession` (B) etter bølgen. Ikke bygg poeng selv.
6. Ingen sanntidsallokering i lydtråden (se `encore-audio/tests/rt_alloc.rs` for idé).

**Ferdig når:** en testfil spilles av fra en kommando, `Tick` kommer jevnt, og vertens mikrofon gir frames med riktig tone. Verifiser med en sinustone fra fil, ikke ekte sang. Clippy er grønn.

---

## Etter bølge 1 (koordinatoren)

Én Opus-review av alle fire grenene samlet. Deretter merge, og kobling: D-avspilling og D-mikrofon → B `ScoringSession` → `HostEvent` → C-skjermen. **Kravet i fase 1:** tre testsanger kan spilles fra start til slutt med vertens mikrofon, og poengtestene passerer.

## Gammel plan for Tauri (parkert)

Den gamle bølge 2 og 3 (Tauri-server, `library.rs`, kanalvalg og pakking) er parkert til en eventuell lokal app. Se «Bølge 2 – web» under.

## Bølge 2 – web (erstatter den gamle bølge 2 og 3)

Gjelder etter at Richard bestemte «web-app først» (se `docs/PLAN.md`, «Web-app først»). Tauri-delene røres ikke.

**Gjort av koordinatoren før bølgen:**

- Rom-meldingene ligger i `crates/salmestar-protocol/src/room.rs`, og TS-typene er generert. Typene er `RoomCreated`, `HostToRelay`, `RelayToHost` og `RejectCode`, pluss konstanter for romkode, maks spillere, meldingsstørrelse og hvor lenge verten kan være borte.
  - Mobilen snakker fortsatt `ClientMessage`/`ServerMessage`. Reléet pakker bare inn med `conn`.
  - `ServerMessage::Rejected` har nå en `code` i stedet for norsk tekst, og det er lagt til en `HostStatus`.
  - `PROTOCOL_VERSION` er nå 2.
- Det finnes skjeletter med eierskap: `crates/salmestar-wasm`, `crates/pitch-wasm` (begge i Cargo-workspacen), `packages/audio-web` og `worker/` (begge i pnpm-workspacen).
- Verktøy er installert på maskinen: målet `wasm32-unknown-unknown` og `wasm-bindgen-cli` 0.2.130. `wasm-bindgen` er låst til samme versjon i `[workspace.dependencies]`.
- **Rotfiler** (`Cargo.toml`, `package.json`, `pnpm-workspace.yaml`, CI) eies av koordinatoren:
  - Byggeskript legges i strømmens egen mappe, f.eks. `crates/salmestar-wasm/build.sh` eller skript i egen `package.json`.
  - Avhengigheter legges i strømmens egen `Cargo.toml` eller `package.json`.
  - Koordinatoren kobler skriptene inn i roten etter merge.
- WASM-utdata (`pkg/`) og `wrangler`-filer (`.wrangler/`) skal ikke committes. Legg `.gitignore` i egen mappe.

| | Strøm | Eier |
| --- | --- | --- |
| E | Poeng i nettleseren: `ScoringSession` som WASM, og `webFeed.ts` | `crates/salmestar-wasm/`, `apps/host/src/feed/webFeed*.ts` |
| F | Lyd i nettleseren: avspilling, klokke, vertsmikrofon og tonehøyde i AudioWorklet | `crates/pitch-wasm/`, `packages/audio-web/` |
| G | Relé: Cloudflare Worker og Durable Object per rom, og testsidene for W0 | `worker/` |
| H | Spillmoduser som ren Rust-logikk med tester: duell, lag, send videre med byttepunkter, turnering 4/8/16 og allsang | `crates/salmestar-core/src/modes/` |

### E – Poeng i nettleseren

- Tynt wasm-bindgen-lag over `salmestar-core::ScoringSession`. Det skal kunne laste sang (UltraStar-tekst og `salmestar.json` som strenger), legge til spillere og motta `PitchFrame`-er. På hvert kall til `tick(t)` gir det ut `HostEvent`-er som JSON, med akkurat de samme typene Tauri sender.
- Bygg med `wasm-pack` eller `wasm-bindgen-cli` til `crates/salmestar-wasm/pkg`, og legg et skript i `package.json`.
- Legg `webFeed.ts` i samme grensesnitt som `fakeFeed.ts` og `tauriFeed.ts` (`apps/host/src/feed/types.ts`). Den tar imot frames fra en kilde (mikrofon eller relé) og en klokke, og driver skjermen.
- **Ferdig når:**
  - Det finnes en felles test som kjører den perfekte falske sangeren gjennom både Rust og WASM, og som gir lik poengsum.
  - I nettleseren, uten Tauri, spilles «Duetten» med falske sangere gjennom WASM og gir 10 000 / 10 000.

### F – Lyd i nettleseren

- `crates/pitch-wasm`: wasm-bindgen over `encore-core::PitchDetector`. Den skal være så liten at den kan lastes i en AudioWorklet.
- `packages/audio-web`:
  - `player.ts`: dekoder og spiller sangens lyd med Web Audio.
  - `clock.ts`: sangklokke fra `AudioContext.currentTime`, `getOutputTimestamp()` og `outputLatency`.
  - `mic.ts`: `getUserMedia` med `echoCancellation`, `noiseSuppression` og `autoGainControl` slått av.
  - `pitch-worklet`: kjører `pitch-wasm` og gir ut `PitchFrame` stemplet med sangtid.
- Pakken skal kunne brukes både av verten og av mobilen.
- **Ferdig når:**
  - En testside spiller `skala-test`.
  - Klokka går jevnt mot lydutgangen (målt avvik logges).
  - En sinustone fra høyttaleren eller en fil gir riktig MIDI-tone gjennom workleten.
  - Testet i Chrome og Safari.

### G – Relé

- `worker/` er én Cloudflare Worker, satt opp med `wrangler.jsonc`:
  - Den serverer de statiske byggene av `apps/host` og `apps/phone` (Workers static assets).
  - Den har én Durable Object per rom, med WebSocket Hibernation API.
  - Den bruker rom-meldingene fra `salmestar-protocol`.
- Rommet:
  - Romkoden er fire bokstaver uten tvetydige tegn.
  - Verten får et `host_token`.
  - Frames fra mobilene går bare til verten. Vertens meldinger går bare til den mobilen de gjelder.
  - Rommet stenges når verten har vært borte i 10 minutter.
  - Ingenting lagres utover tilkoblingene, og tonehøyde logges ikke.
  - Grenser: maks 12 spillere per rom, maks pakkestørrelse, og ratebegrensning per tilkobling.
- Testsidene for W0 (`worker/spike/`):
  - **Mobilside:** leser mikrofonen og viser tonen. Bruk workleten fra `spike/phone-mic` til F er ferdig.
  - **Vertsside:** viser kurven og median og høyeste forsinkelse.
- Lokalt med `wrangler dev`. **Ikke deploy.** Koordinatoren deployer testadressen etter at Richard har sagt ja.
- **Ferdig når:**
  - Tester med Miniflare (eller vitest-pool-workers) dekker oppretting, join, ruting, vertstoken, ny tilkobling og at rommet stenges.
  - To nettleserfaner mot `wrangler dev` viser kurven med forsinkelse under 50 ms lokalt.

### H – Spillmoduser

- Uendret fra den gamle bølge 2 (G der). Dette er ren Rust i `salmestar-core`, uavhengig av web eller Tauri, med tester for hver modus.

### Etter bølge 2 (koordinatoren)

- Én Opus-review av alle fire grenene samlet, deretter merge.
- Kobling for W1: F-mikrofon og F-klokke inn i E `webFeed`, og videre til skjermen. `apps/host` velger web-feeden når den ikke kjører i Tauri. Falsk feed beholdes som utviklingsvalg.
- Deploy av W0-testsidene til `*.workers.dev` når Richard sier ja, så han kan teste mobilene.

## Bølge 3 – web

| | Strøm | Eier |
| --- | --- | --- |
| I | Mobilklient: QR og romkode, lobby, join, klokkesynk, ny tilkobling, Wake Lock og frames via reléet | `apps/phone/` |
| J | Sangbibliotek i nettleseren: frie salmer som statiske filer med indeks, import av mappe og zip til IndexedDB/OPFS, validering og sangvalg med filter | `apps/host/src/library/`, `scripts/build-songs` |
| K | Kirkeglass-design, fire PixiJS-temaer, kommentatorfigur og lokale fonter | `apps/host/src/theme/`, `content/themes/` |

Deretter kobles modusene inn i skjermene, og humortekst og lydeffekter legges inn. Til slutt kommer deploy til `salmestar.sundaysuite.app` og riggtest (W6).
