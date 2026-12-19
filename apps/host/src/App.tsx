import { useMemo, useState } from "preact/hooks";
import { api } from "./api";
import { createTauriFeed, isTauri, selectFeed } from "./feed";
import { DevBar } from "./screens/game/DevBar";
import { GameScreen } from "./screens/game/GameScreen";
import { StartScreen } from "./screens/start/StartScreen";
import { uiText } from "./uiText";

// I Tauri: sangvalg → spillskjerm drevet av HostEvent-er fra Rust.
// I nettleser (eller med ?feed=fake): bare spillskjermen med falsk sanger (se feed/).
export function App() {
  const live = isTauri() && new URLSearchParams(location.search).get("feed") !== "fake";
  return live ? <LiveApp /> : <BrowserApp />;
}

function BrowserApp() {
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
      <button
        class="corner-button"
        onClick={() => {
          api.stop().finally(() => setPlaying(false));
        }}
      >
        {uiText.start.avslutt}
      </button>
    </>
  );
}
