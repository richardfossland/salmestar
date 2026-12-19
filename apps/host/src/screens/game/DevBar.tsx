import { useEffect, useState } from "preact/hooks";
import { SCENARIOS, SCENARIO_IDS, type GameFeed, type ScenarioId } from "../../feed";
import type { FakeFeed } from "../../feed/fakeFeed";

/** Utviklingsknapper over spillskjermen. Vises bare med falsk feed (nettleser), og skjules med «H». */
export function DevBar({ feed }: { feed: GameFeed }) {
  const fake = feed as FakeFeed;
  const [, bump] = useState(0);
  const [hidden, setHidden] = useState(new URLSearchParams(location.search).get("bar") === "0");

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "h" || e.key === "H") setHidden((h) => !h);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  if (hidden) return null;
  const rerender = () => bump((n) => n + 1);
  return (
    <div class="devbar" role="toolbar" aria-label="Utviklingsverktøy">
      {SCENARIO_IDS.map((id: ScenarioId) => (
        <button
          key={id}
          class={fake.scenario === id ? "on" : ""}
          onClick={() => {
            fake.restart(id);
            rerender();
          }}
        >
          {SCENARIOS[id].label}
        </button>
      ))}
      <span class="sep" />
      <button
        onClick={() => {
          fake.setPaused(!fake.paused);
          rerender();
        }}
      >
        {fake.paused ? "Spill" : "Pause"}
      </button>
      {[1, 2, 4].map((s) => (
        <button
          key={s}
          class={fake.speed === s ? "on" : ""}
          onClick={() => {
            fake.setSpeed(s);
            rerender();
          }}
        >
          {s}×
        </button>
      ))}
      <button onClick={() => fake.restart()}>På nytt</button>
      <span class="hint">H skjuler</span>
    </div>
  );
}
