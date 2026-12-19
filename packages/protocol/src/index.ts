// Typene er generert fra crates/salmestar-protocol. Ikke rediger generated/ for hånd.
export type { PitchFrame } from "./generated/PitchFrame";
export type { Player } from "./generated/Player";
export type { MicSource } from "./generated/MicSource";
export type { GameMode } from "./generated/GameMode";
export type { Difficulty } from "./generated/Difficulty";
export type { PhoneScreen } from "./generated/PhoneScreen";
export type { ClientMessage } from "./generated/ClientMessage";
export type { ServerMessage } from "./generated/ServerMessage";
export type { HostEvent } from "./generated/HostEvent";
export type { SongView } from "./generated/SongView";
export type { LineView } from "./generated/LineView";
export type { NoteView } from "./generated/NoteView";
export type { NoteKind } from "./generated/NoteKind";
export type { LineRating } from "./generated/LineRating";
export type { Lane } from "./generated/Lane";
export type { PlayerResult } from "./generated/PlayerResult";

/** Tauri-hendelsesnavnet for HostEvent. Må være lik HOST_EVENT i Rust. */
export const HOST_EVENT = "salmestar://host";

/** Må være lik PROTOCOL_VERSION i crates/salmestar-protocol/src/lib.rs. */
export const PROTOCOL_VERSION = 1;
