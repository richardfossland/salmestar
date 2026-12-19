import { createFakeFeed } from "./fakeFeed";
import { SCENARIO_IDS, type ScenarioId } from "./demoSongs";
import { createTauriFeed, isTauri } from "./tauriFeed";
import type { GameFeed } from "./types";

export type { GameFeed, HostEventHandler } from "./types";
export { createFakeFeed, type FakeFeed } from "./fakeFeed";
export { createTauriFeed, isTauri } from "./tauriFeed";
export { createWebFeed, type WebFeed, type FrameSource, type ScoringEngine } from "./webFeed";
export { SCENARIOS, SCENARIO_IDS, type ScenarioId } from "./demoSongs";

/**
 * Velger kilde: Tauri-hendelser i appen, falsk sanger i nettleseren.
 * `?feed=fake` tvinger falsk sanger, og `?scenario=solo|duet|four|duet4` velger oppsett.
 */
export function selectFeed(search = typeof location === "undefined" ? "" : location.search): GameFeed {
  const q = new URLSearchParams(search);
  if (q.get("feed") !== "fake" && isTauri()) return createTauriFeed();
  const s = q.get("scenario") as ScenarioId | null;
  const speed = Number(q.get("speed") ?? 1);
  return createFakeFeed({
    scenario: s && SCENARIO_IDS.includes(s) ? s : "four",
    speed: Number.isFinite(speed) && speed > 0 ? speed : 1,
    loop: q.get("loop") !== "0",
  });
}
