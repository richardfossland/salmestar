import { Application } from "pixi.js";
import { useEffect, useRef } from "preact/hooks";
import type { GameFeed } from "../../feed";
import { GameStore } from "../../game/store";
import { GameScene } from "../../scene/GameScene";
import { kirkeglassTheme } from "../../scene/themes/kirkeglass";
import { readPalette, type SceneTheme } from "../../scene/theme";

interface Props {
  feed: GameFeed;
  /** Bytt tema her når flere finnes (bølge 2). */
  theme?: SceneTheme;
  /** Lar utviklingsverktøy hente ut tilstanden (bare i nettleser). */
  onStore?: (store: GameStore) => void;
}

/** Storskjermens spillskjerm: PixiJS-lerret som tegner `HostEvent`-er fra feeden. */
export function GameScreen({ feed, theme = kirkeglassTheme, onStore }: Props) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let cancelled = false;
    let teardown: (() => void) | null = null;

    (async () => {
      const palette = readPalette();
      const app = new Application();
      await app.init({
        resizeTo: el,
        background: palette.bg,
        antialias: true,
        autoDensity: true,
        resolution: Math.min(window.devicePixelRatio || 1, 2),
      });
      if (cancelled) {
        app.destroy(true, { children: true });
        return;
      }
      el.appendChild(app.canvas);

      const store = new GameStore();
      onStore?.(store);
      const scene = new GameScene(app, store, theme, palette);
      const unsubscribe = feed.subscribe((e) => store.dispatch(e, performance.now()));
      // Bare i utvikling: lar oss måle bildekostnad fra konsollen (se docs i rapporten).
      if (import.meta.env.DEV) (window as unknown as Record<string, unknown>).__salmestar = { app, scene, store };
      const onResize = () => scene.resize(app.screen.width, app.screen.height);
      app.renderer.on("resize", onResize);
      app.ticker.add((t) => scene.update(performance.now(), t.deltaMS));

      teardown = () => {
        unsubscribe();
        app.renderer.off("resize", onResize);
        scene.destroy();
        app.destroy(true, { children: true });
      };
    })();

    return () => {
      cancelled = true;
      teardown?.();
    };
  }, [feed, theme]);

  return <div ref={host} class="game-host" />;
}
