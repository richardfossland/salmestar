# Storskjermen (`apps/host`)

Tegner spillet med PixiJS, bare fra `HostEvent`-er. Skjermen regner ingen poeng selv.

## Kjøre i nettleser uten Rust

```bash
pnpm --filter @salmestar/host dev
```

Åpne `http://localhost:1420/`. Utenfor Tauri bruker skjermen `fakeFeed` (en falsk sanger i TS).
Parametere: `?scenario=solo|duet|four|duet4`, `&speed=2`, `&loop=0`, `&bar=0` (skjul knappene; «H» veksler).
`?feed=fake` tvinger falsk feed også inne i Tauri. Inne i Tauri brukes `tauriFeed` (hendelsen `HOST_EVENT`).

## Rundeflyt i appen (`host_ready`)

Tauri spiller ikke av hendelser på nytt. Skjermen kaller derfor `host_ready` **etter** at `listen(HOST_EVENT)` er klar
(`src/feed/tauriFeed.ts`). Rust (`src-tauri/src/game.rs`) sender da `SongLoaded`, gjeldende `Score` og eventuelt `Finished`,
og starter sangen første gang. Sangvalget (`src/screens/start/`) kaller `game_start`; «Til sangvalg» kaller `game_stop`.
Feil i webvisningen sendes til vertsloggen med `host_log` (`src/hostLog.ts`).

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
