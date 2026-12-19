# SalmeStar

Ironisk SingStar-spill med salmer for ungdomsklubb, tensing og klasserom.
Full plan: `docs/PLAN.md`. Seksjonen «Endringer 19. des.» er gjeldende der den avviker fra resten.
Arbeidsstrømmer og briefer: `docs/AGENTS.md`.

## Stack
- Tauri 2 (Rust) i `src-tauri/`. Preact + signals + TS + Vite i `apps/host` (storskjerm) og `apps/phone` (mobil). PixiJS tegner spillet.
- `crates/encore-core`: kopi av Encores kjerne (MIT). Parser, tonehøyde og poeng. **Endre så lite som mulig**, og før hver endring i `crates/encore-core/PATCHES.md`.
- `crates/salmestar-core`: SalmeStar-regler oppå encore-core.
- `crates/salmestar-protocol`: alle meldingstyper. TS genereres til `packages/protocol/src/generated/` (rediger aldri disse for hånd).
- axum for HTTPS/HTTP mot mobil, cpal + symphonia for lyd. pnpm-workspace + Cargo-workspace.

## Regler
- All brukertekst på norsk bokmål. Humortekst ligger i `content/*.json`, aldri hardkodet.
- Poeng regnes i Rust. Storskjermen tegner bare `HostEvent`-er, og regner ingenting selv.
- Ingen lydstrøm over nettverket, bare `PitchFrame`-pakker.
- Ingen innlogging, ingen skytjenester, ingen eksterne kall ved kjøring. Fonter og lyd ligger lokalt.
- UltraStar-formatet leses uendret. SalmeStar-data ligger i `salmestar.json`.
- **Aldri kopier GPL-kode** (UltraStar Deluxe, Vocaluxe, Performous, aubio/AllKaraoke `yin*`). MIT/Apache/0BSD-kode får kildekommentar øverst i fila og en linje i `THIRD_PARTY_NOTICES.md`.
- `crates/salmestar-protocol` er kontrakten mellom arbeidsstrømmene. Endringer der går via koordinatoren.
- Hold deg innenfor filene din arbeidsstrøm eier (se `docs/AGENTS.md`). `src-tauri/src/lib.rs` får bare én `mod`-linje og registreringer per strøm.
- Kjør alle sjekker under før hver commit.

## Kommandoer
- `pnpm install` – første gang
- `pnpm dev` – Tauri-vert i utviklingsmodus
- `pnpm test` – alle TS-tester (Vitest)
- `pnpm typecheck` og `pnpm build` – TS-typesjekk og bygg av begge frontendene
- `cargo test --workspace` – alle Rust-tester (genererer også TS-protokolltypene)
- `cargo clippy --workspace --all-targets -- -D warnings`
