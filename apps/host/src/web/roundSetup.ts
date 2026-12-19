// Rene hjelpere for web-runden (testbare uten nettleser og WASM).
import type { Lane, PitchFrame } from "@salmestar/protocol";
import type { PlayerSetup, StartRequest } from "../api";

/** Samme oppsett som `game.rs` lager i Tauri: én bane per spiller. */
export function buildLanes(req: StartRequest): Lane[] {
  return req.players.map((p: PlayerSetup) => ({
    player: {
      id: p.id,
      name: p.name,
      color: p.color,
      avatar: p.avatar,
      source:
        p.input.kind === "host"
          ? { kind: "host", device: p.input.deviceId, channel: p.input.channel }
          : { kind: "host", device: "falsk-sanger", channel: 0 },
      latencyMs: p.latencyMs,
      connected: true,
    },
    trackIndex: p.trackIndex,
  }));
}

/** JSON til `WasmSession` (`RoundConfig` i `crates/salmestar-wasm`). */
export function roundConfigJson(req: StartRequest): string {
  return JSON.stringify({ lanes: buildLanes(req), difficulty: req.difficulty, mode: req.mode });
}

/**
 * Leverer ferdig utregnede frames fra den falske sangeren i takt med sangklokka, som om de
 * kom fra en mikrofon. `due(t)` gir alle frames med `t` ≤ klokka som ikke er levert ennå.
 */
export function createFramePump(frames: readonly PitchFrame[]): { due(songMs: number): PitchFrame[] } {
  const sorted = [...frames].sort((a, b) => a.t - b.t);
  let i = 0;
  return {
    due(songMs) {
      const out: PitchFrame[] = [];
      while (i < sorted.length && sorted[i]!.t <= songMs) out.push(sorted[i++]!);
      return out;
    },
  };
}

/** Enhetene som skal åpnes: én mikrofon per enhets-id, uansett hvor mange spillere som deler den. */
export function micDevices(req: StartRequest): string[] {
  const ids = req.players.flatMap((p) => (p.input.kind === "host" ? [p.input.deviceId] : []));
  return [...new Set(ids)];
}

/** Enhets-id-en som betyr «nettleserens standardmikrofon». */
export const DEFAULT_MIC = "default";
