# Storskjermen (`apps/host`)

Tegner spillet med PixiJS, bare fra `HostEvent`-er. Skjermen regner ingen poeng selv.

## Kjøre i nettleser uten Rust

```bash
pnpm --filter @salmestar/host dev
```

Åpne `http://localhost:1420/`. Utenfor Tauri bruker skjermen `fakeFeed` (en falsk sanger i TS).
Parametere: `?scenario=solo|duet|four|duet4`, `&speed=2`, `&loop=0`, `&bar=0` (skjul knappene; «H» veksler).
`?feed=fake` tvinger falsk feed også inne i Tauri. Inne i Tauri brukes `tauriFeed` (hendelsen `HOST_EVENT`).

## TODO for koordinatoren: `host_ready`

Tauri spiller ikke av hendelser på nytt. Skjermen kaller derfor Tauri-kommandoen `host_ready` **etter** at `listen(HOST_EVENT)` er klar
(`src/feed/tauriFeed.ts`, hver gang den abonnerer, også etter reload). Rust må:

1. registrere kommandoen `host_ready` i `src-tauri` (finnes ikke ennå; til da gir skjermen én konsolladvarsel), og
2. først da sende `SongLoaded` (og gjeldende `Score` osv. hvis en sang allerede pågår), ellers blir skjermen tom.

## Tekst

All vanlig brukertekst (rangeringsord, «Resultat», «Kombo», ventetekst) ligger i `content/ui.nb.json` og leses via `src/uiText.ts`.

## Oppbygging

- `src/feed/` kildene til `HostEvent` (`tauriFeed`, `fakeFeed` med `fakeSession`/`fakeSinger`/`demoSongs`).
- `src/game/` ren logikk uten Pixi og med tester: tid → x, MIDI → y, aktiv linje, stavelsesmarkør, klokke, tilstand, oppsett.
- `src/scene/` PixiJS: `GameScene`, `LaneView`, `LyricsView`, `Overlays`. `theme.ts` er kontrakten for temaer.
- `src/scene/themes/kirkeglass.ts` standardtemaet (bakgrunn og notestil). Nye temaer implementerer `SceneTheme`
  (`createBackground` og `noteStyle`) og sendes inn som `theme` til `GameScreen`.
- `src/screens/game/` Preact-skjermen som eier Pixi-appen.

Måle bildekostnad i dev-modus (konsollen): `window.__salmestar` gir `{ app, scene, store }`.
