// Kommandoene vertsappen (src-tauri) tilbyr storskjermen. Typene er generert fra Rust (ts-rs).
import { invoke } from "@tauri-apps/api/core";
import type { InputDeviceInfo } from "./generated/InputDeviceInfo";
import type { SongSummary } from "./generated/SongSummary";
import type { StartRequest } from "./generated/StartRequest";

export type { InputChoice } from "./generated/InputChoice";
export type { InputDeviceInfo } from "./generated/InputDeviceInfo";
export type { PlayerSetup } from "./generated/PlayerSetup";
export type { SongSummary } from "./generated/SongSummary";
export type { StartRequest } from "./generated/StartRequest";

export const api = {
  listSongs: () => invoke<SongSummary[]>("game_list_songs"),
  listInputs: () => invoke<InputDeviceInfo[]>("audio_list_inputs"),
  start: (request: StartRequest) => invoke<void>("game_start", { request }),
  stop: () => invoke<void>("game_stop"),
};
