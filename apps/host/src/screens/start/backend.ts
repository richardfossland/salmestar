// Det sangvalget trenger fra vertsmaskinen: Tauri-kommandoer i appen, eller web-runden i nettleseren.
import { api, type InputDeviceInfo, type SongSummary, type StartRequest } from "../../api";

export interface StartBackend {
  listSongs(): Promise<SongSummary[]>;
  listInputs(): Promise<InputDeviceInfo[]>;
  /** Gjør runden klar. Kalles direkte fra klikket på «Syng!» (nettleseren krever det for lyd). */
  start(request: StartRequest): Promise<void>;
  /** Kanalvalg for lydkort med flere kanaler (bare i Tauri). */
  channels: boolean;
  /**
   * Restforsinkelse (ms) for vertens mikrofon før kalibrering. Tauri: 30 ms (cpal oppgir ikke alt).
   * Web: 0, fordi klokka allerede trekker fra forsinkelsen nettleseren oppgir.
   */
  hostLatencyMs: number;
}

export const tauriBackend: StartBackend = {
  listSongs: api.listSongs,
  listInputs: api.listInputs,
  start: api.start,
  channels: true,
  hostLatencyMs: 30,
};
