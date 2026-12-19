// Sangvalget i nettleseren: sanger fra bygget, mikrofoner fra nettleseren, runden fra `round.ts`.
import type { InputDeviceInfo } from "../api";
import type { StartBackend } from "../screens/start/backend";
import { uiText } from "../uiText";
import { DEFAULT_MIC } from "./roundSetup";
import { webSongs } from "./songs";
import type { WebRound } from "./round";

/** Mikrofonene nettleseren viser. Navnene er tomme til brukeren har gitt tillatelse én gang. */
export async function listWebInputs(): Promise<InputDeviceInfo[]> {
  const standard: InputDeviceInfo = {
    id: DEFAULT_MIC,
    name: uiText.start.standardMikrofon,
    channels: 1,
    sampleRate: 0,
    isDefault: true,
  };
  if (!navigator.mediaDevices?.enumerateDevices) return [standard];
  const devices = await navigator.mediaDevices.enumerateDevices();
  const mics = devices.filter((d) => d.kind === "audioinput" && d.deviceId && d.deviceId !== "default");
  return [
    standard,
    ...mics.map((d, i): InputDeviceInfo => ({
      id: d.deviceId,
      name: d.label || uiText.mikrofonNavn(i + 1),
      channels: 1,
      sampleRate: 0,
      isDefault: false,
    })),
  ];
}

/** Norsk tekst for feil når runden starter (oftest mikrofontillatelse). */
export function startErrorText(e: unknown): string {
  const name = e instanceof DOMException || e instanceof Error ? e.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") return uiText.start.mikrofonNektet;
  if (name === "NotFoundError" || name === "OverconstrainedError") return uiText.start.ingenMikrofon;
  if (name === "NotReadableError") return uiText.start.mikrofonOpptatt;
  return uiText.start.startFeilet.replace("{feil}", e instanceof Error ? e.message : String(e));
}

export function createWebBackend(onRound: (round: WebRound) => void): StartBackend {
  return {
    listSongs: async () => webSongs().map((s) => s.summary),
    listInputs: listWebInputs,
    async start(request) {
      // Lag lydkonteksten før første await, mens klikket fortsatt gjelder (Safari).
      const ctx = new AudioContext({ latencyHint: "interactive" });
      const song = webSongs().find((s) => s.summary.dir === request.songDir);
      if (!song) {
        void ctx.close();
        throw new Error(uiText.start.ukjentSang);
      }
      try {
        const { startWebRound } = await import("./round");
        onRound(await startWebRound(ctx, request, song));
      } catch (e) {
        throw new Error(startErrorText(e));
      }
    },
    channels: false,
    hostLatencyMs: 0,
  };
}
