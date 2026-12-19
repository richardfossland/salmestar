//! Rom og relé for web-versjonen (se «Web-app først» i `docs/PLAN.md`).
//!
//! Reléet er én Cloudflare Durable Object per rom. Det regner ingenting og
//! lagrer ingenting utover hvem som er koblet til. Mobilen snakker fortsatt
//! [`ClientMessage`]/[`ServerMessage`] med verten; reléet pakker bare inn
//! meldingene med hvilken tilkobling (`conn`) de kom fra eller skal til.
//!
//! Flyt:
//! 1. Verten kaller `POST /api/rooms` og får [`RoomCreated`].
//! 2. Verten åpner `wss://…/api/rooms/{code}/host?token={host_token}` og sender
//!    [`HostToRelay`], mottar [`RelayToHost`].
//! 3. Mobilen åpner `wss://…/api/rooms/{code}/play` og sender [`ClientMessage`]
//!    (først `Join`), mottar [`ServerMessage`].
//!
//! Konstantene under må være like dem i `packages/protocol/src/index.ts`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ClientMessage, ServerMessage};

/// Romkoden har så mange tegn.
pub const ROOM_CODE_LEN: usize = 4;
/// Tegnene en romkode lages av: store bokstaver uten I og O (forveksles med 1 og 0).
pub const ROOM_CODE_ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ";
/// Høyst så mange mobiler i ett rom.
pub const MAX_PLAYERS_PER_ROOM: usize = 12;
/// Største tillatte melding (byte) over WebSocket.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024;
/// Rommet stenges når verten har vært borte så lenge (ms).
pub const HOST_GRACE_MS: f64 = 10.0 * 60.0 * 1000.0;

/// Svar på `POST /api/rooms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct RoomCreated {
    pub protocol_version: u32,
    /// F.eks. "KXBR". Vises stort på storskjermen og ligger i QR-koden.
    pub code: String,
    /// Hemmelig. Bare verten har det; uten det kan ingen koble seg på som vert.
    pub host_token: String,
}

/// Vert → relé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum HostToRelay {
    /// Send til én mobil.
    ToPlayer { conn: String, msg: ServerMessage },
    /// Send til alle tilkoblede mobiler.
    ToAll { msg: ServerMessage },
    /// Kast ut en mobil (den får `Rejected { code: Kicked }`).
    Kick { conn: String },
    /// Steng rommet for godt (alle mobiler får `Rejected { code: RoomClosed }`).
    Close,
}

/// Relé → vert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum RelayToHost {
    /// Første melding etter at verten koblet til (også ved ny tilkobling).
    /// `conns` er mobilene som allerede er koblet til.
    Ready { code: String, conns: Vec<String> },
    PlayerConnected { conn: String },
    PlayerDisconnected { conn: String },
    /// En melding fra en mobil, uendret.
    FromPlayer { conn: String, msg: ClientMessage },
}

/// Hvorfor en mobil blir avvist. Mobilen slår opp teksten i `content/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum RejectCode {
    RoomNotFound,
    RoomFull,
    RoomClosed,
    WrongVersion,
    Kicked,
    /// For mange eller for store meldinger.
    TooMuchTraffic,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PitchFrame;

    #[test]
    fn relay_to_host_wraps_client_message() {
        let m = RelayToHost::FromPlayer {
            conn: "c1".into(),
            msg: ClientMessage::Frames {
                frames: vec![PitchFrame { player_id: "p1".into(), t: 1.0, midi: None, clarity: 0.0, rms: 0.0 }],
            },
        };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"type":"fromPlayer","conn":"c1","msg":{"type":"frames","frames":[{"playerId":"p1","t":1.0,"midi":null,"clarity":0.0,"rms":0.0}]}}"#
        );
    }

    #[test]
    fn host_to_relay_to_player_shape() {
        let m = HostToRelay::ToPlayer { conn: "c2".into(), msg: ServerMessage::HostStatus { connected: false } };
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(json, r#"{"type":"toPlayer","conn":"c2","msg":{"type":"hostStatus","connected":false}}"#);
        assert_eq!(serde_json::from_str::<HostToRelay>(&json).unwrap(), m);
    }

    #[test]
    fn rejected_carries_code() {
        let m = ServerMessage::Rejected { code: RejectCode::RoomFull };
        assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"type":"rejected","code":"roomFull"}"#);
    }

    #[test]
    fn room_created_shape() {
        let r = RoomCreated { protocol_version: 2, code: "KXBR".into(), host_token: "t".into() };
        assert_eq!(serde_json::to_string(&r).unwrap(), r#"{"protocolVersion":2,"code":"KXBR","hostToken":"t"}"#);
    }

    #[test]
    fn alphabet_has_no_ambiguous_letters() {
        assert!(!ROOM_CODE_ALPHABET.contains('I') && !ROOM_CODE_ALPHABET.contains('O'));
        assert_eq!(ROOM_CODE_ALPHABET.len(), 24);
    }
}
