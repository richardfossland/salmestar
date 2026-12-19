import { useMemo, useRef, useState } from "preact/hooks";
import { api } from "./api";
import { createTauriFeed, isTauri, selectFeed, type GameFeed } from "./feed";
import { DevBar } from "./screens/game/DevBar";
import { GameScreen } from "./screens/game/GameScreen";
import { tauriBackend } from "./screens/start/backend";
import { StartScreen } from "./screens/start/StartScreen";
import { uiText } from "./uiText";
import { createWebBackend } from "./web/backend";
import type { WebRound } from "./web/round";

// Tre måter å kjøre storskjermen på:
// - Tauri-appen (parkert): sangvalg → HostEvent-er fra Rust.
// - Nettleser (web-app, W1): sangvalg → lyd, mikrofon og poeng i nettleseren (WASM).
// - `?feed=fake`: bare spillskjermen med falsk sanger i TypeScript, til utvikling av skjermen.
export function App() {
  const q = new URLSearchParams(location.search);
  if (q.get("feed") === "fake") return <DemoApp />;
  return isTauri() ? <LiveApp /> : <WebApp />;
}

function DemoApp() {
  const feed = useMemo(() => selectFeed(), []);
  return (
    <>
      <GameScreen feed={feed} />
      {feed.kind === "fake" && <DevBar feed={feed} />}
    </>
  );
}

function LiveApp() {
  // Ny feed per runde, så skjermen kaller host_ready og får SongLoaded på nytt.
  const [round, setRound] = useState(0);
  const [playing, setPlaying] = useState(false);
  const feed = useMemo(() => createTauriFeed(), [round]);

  if (!playing) {
    return (
      <StartScreen
        backend={tauriBackend}
        onStarted={() => {
          setRound((r) => r + 1);
          setPlaying(true);
        }}
      />
    );
  }
  return (
    <>
      <GameScreen key={round} feed={feed} />
      <button class="corner-button" onClick={() => void api.stop().finally(() => setPlaying(false))}>
        {uiText.start.avslutt}
      </button>
    </>
  );
}

function WebApp() {
  const [current, setCurrent] = useState<{ n: number; feed: GameFeed } | null>(null);
  const round = useRef<WebRound | null>(null);
  const backend = useMemo(
    () =>
      createWebBackend((r) => {
        round.current?.stop();
        round.current = r;
      }),
    [],
  );

  if (!current) {
    return (
      <StartScreen
        backend={backend}
        onStarted={() => {
          if (round.current) setCurrent((c) => ({ n: (c?.n ?? 0) + 1, feed: round.current!.feed }));
        }}
      />
    );
  }
  return (
    <>
      <GameScreen key={current.n} feed={current.feed} />
      <button
        class="corner-button"
        onClick={() => {
          round.current?.stop();
          round.current = null;
          setCurrent(null);
        }}
      >
        {uiText.start.avslutt}
      </button>
    </>
  );
}
