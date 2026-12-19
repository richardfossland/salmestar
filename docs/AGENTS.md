# Arbeidsstrømmer og agentbriefer

Koordinatoren (hovedsessionen) eier `crates/salmestar-protocol`, `CLAUDE.md`, `docs/`, rotfilene og all merging.
Hver arbeidsstrøm kjører som egen session i egen worktree på egen gren (`ws/<bokstav>-<navn>`), på Sonnet.
Etter hver bølge tar én Opus-review alt samlet, deretter merger koordinatoren.

**Felles regler for alle strømmer**

- Les `CLAUDE.md` og «Endringer 19. des.» i `docs/PLAN.md` først.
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

## Bølge 2 (etter fase 0-svaret fra Richard)

| | Strøm | Eier |
| --- | --- | --- |
| E | Mobilklient, lobby med QR, valgt transport, klokkesynk, ny tilkobling, Wake Lock | `apps/phone/`, `src-tauri/src/server/` |
| F | Sangbibliotek: import av mappe og zip, validering, rettighetsskjema, sangvalg med filter | `src-tauri/src/library.rs`, `apps/host/src/screens/library/` |
| G | Spillmoduser som ren Rust-logikk med tester (duell, lag, send videre med byttepunkter, turnering 4/8/16, allsang) | `crates/salmestar-core/src/modes/` |
| H | Kirkeglass-design, fire PixiJS-temaer, kommentatorfigur, lokale fonter | `apps/host/src/theme/`, `content/themes/` |

## Bølge 3

Modusene kobles inn i skjermene, humortekst (Richard redigerer), lydeffekter, kalibrering ut → inn og kanalvalg for lydanlegg, pakking for macOS og Windows, og lisensfil for `licensed`-pakker.
