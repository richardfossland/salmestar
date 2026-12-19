import { useMemo } from "preact/hooks";
import { selectFeed } from "./feed";
import { DevBar } from "./screens/game/DevBar";
import { GameScreen } from "./screens/game/GameScreen";

// Skjermene (lobby, sangvalg, resultat …) kommer i apps/host/src/screens/. Foreløpig vises bare spillskjermen:
// i Tauri tegner den HostEvent-er fra Rust, i nettleser en falsk sanger (se feed/).
export function App() {
  const feed = useMemo(() => selectFeed(), []);
  return (
    <>
      <GameScreen feed={feed} />
      {feed.kind === "fake" && <DevBar feed={feed} />}
    </>
  );
}
