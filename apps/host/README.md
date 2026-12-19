# Storskjermen (`apps/host`)

Tegner spillet med PixiJS, bare fra `HostEvent`-er. Skjermen regner ingen poeng selv.

## Kjøre i nettleser uten Rust

```bash
pnpm --filter @salmestar/host dev
```

Åpne `http://localhost:1420/`. Utenfor Tauri bruker skjermen `fakeFeed` (en falsk sanger i TS).
Parametere: `?scenario=solo|duet|four|duet4`, `&speed=2`, `&loop=0`, `&bar=0` (skjul knappene; «H» veksler).
`?feed=fake` tvinger falsk feed også inne i Tauri. Inne i Tauri brukes `tauriFeed` (hendelsen `HOST_EVENT`).

## Oppbygging

- `src/feed/` kildene til `HostEvent` (`tauriFeed`, `fakeFeed` med `fakeSession`/`fakeSinger`/`demoSongs`).
- `src/game/` ren logikk uten Pixi og med tester: tid → x, MIDI → y, aktiv linje, stavelsesmarkør, klokke, tilstand, oppsett.
- `src/scene/` PixiJS: `GameScene`, `LaneView`, `LyricsView`, `Overlays`. `theme.ts` er kontrakten for temaer.
- `src/scene/themes/kirkeglass.ts` standardtemaet (bakgrunn og notestil). Nye temaer implementerer `SceneTheme`
  (`createBackground` og `noteStyle`) og sendes inn som `theme` til `GameScreen`.
- `src/screens/game/` Preact-skjermen som eier Pixi-appen.

Måle bildekostnad i dev-modus (konsollen): `window.__salmestar` gir `{ app, scene, store }`.
