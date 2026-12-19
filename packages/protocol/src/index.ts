// Typene er generert fra crates/salmestar-protocol. Ikke rediger generated/ for hånd.
export type { PitchFrame } from "./generated/PitchFrame";
export type { Player } from "./generated/Player";
export type { MicSource } from "./generated/MicSource";
export type { GameMode } from "./generated/GameMode";
export type { Difficulty } from "./generated/Difficulty";
export type { PhoneScreen } from "./generated/PhoneScreen";
export type { ClientMessage } from "./generated/ClientMessage";
export type { Rejoin } from "./generated/Rejoin";
export type { ServerMessage } from "./generated/ServerMessage";
export type { HostEvent } from "./generated/HostEvent";
export type { SongView } from "./generated/SongView";
export type { LineView } from "./generated/LineView";
export type { NoteView } from "./generated/NoteView";
export type { NoteKind } from "./generated/NoteKind";
export type { LineRating } from "./generated/LineRating";
export type { Lane } from "./generated/Lane";
export type { PlayerResult } from "./generated/PlayerResult";
export type { RoomCreated } from "./generated/RoomCreated";
export type { HostToRelay } from "./generated/HostToRelay";
export type { RelayToHost } from "./generated/RelayToHost";
export type { RejectCode } from "./generated/RejectCode";

/** Tauri-hendelsesnavnet for HostEvent. Må være lik HOST_EVENT i Rust. */
export const HOST_EVENT = "salmestar://host";

/** Må være lik PROTOCOL_VERSION i crates/salmestar-protocol/src/lib.rs. */
export const PROTOCOL_VERSION = 3;

// Rom og relé. Må være lik konstantene i crates/salmestar-protocol/src/room.rs.
export const ROOM_CODE_LEN = 4;
export const ROOM_CODE_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ";
export const MAX_PLAYERS_PER_ROOM = 12;
export const MAX_MESSAGE_BYTES = 16 * 1024;
export const HOST_GRACE_MS = 10 * 60 * 1000;
