//! SalmeStar-protokollen: alt som går mellom mobil, vert og lydkort.
//!
//! Dette er KONTRAKTEN alle arbeidsstrømmer bygger på. Endringer her krever
//! at koordinatoren godkjenner dem, fordi mobil, vert og poengmotor alle leser den.
//!
//! - TypeScript-typene i `packages/protocol/src/generated/` lages fra denne fila
//!   med `cargo test -p salmestar-protocol`. Rediger aldri de genererte filene.
//! - Alle tider er millisekunder (f64). `t` i [`PitchFrame`] er vertens sangklokke
//!   i det øyeblikket lyden ble fanget: etter klokkesynk (mobil) og etter den
//!   forsinkelsen lyd-API-et selv melder (cpal), men FØR spillerens kalibrerte
//!   `Player.latency_ms` er trukket fra. Den trekkes fra nøyaktig én gang, i
//!   `ScoringSession` i `salmestar-core`. Ikke trekk den fra noe annet sted.
//! - Ingen lyd går over nettet, bare [`PitchFrame`].

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub mod room;
pub use room::RejectCode;

/// Protokollversjon. Økes ved brytende endringer; mobilen viser «oppdater siden» ved avvik.
pub const PROTOCOL_VERSION: u32 = 3;

/// Én tonehøydemåling fra én mikrofon, ca. hvert 20. ms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct PitchFrame {
    pub player_id: String,
    /// Vertens sangklokke (ms) da lyden ble fanget, etter klokkesynk, men før
    /// `Player.latency_ms` er trukket fra (det gjør `ScoringSession`).
    pub t: f64,
    /// MIDI-tone (69 = A4), `None` når ingen tone ble funnet.
    pub midi: Option<f32>,
    /// Klarhet fra McLeod, 0–1.
    pub clarity: f32,
    /// Volum (RMS), 0–1.
    pub rms: f32,
}

/// Hvor lyden til en spiller kommer fra.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum MicSource {
    /// Mobil via QR-kode.
    Phone,
    /// Mikrofon på verten (innebygd eller lydkort), med kanal 1–N.
    Host { device: String, channel: u16 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct Player {
    pub id: String,
    pub name: String,
    /// CSS-farge, f.eks. "#1d4ed8".
    pub color: String,
    /// Avatar-id fra content/avatars, f.eks. "orgel".
    pub avatar: String,
    pub source: MicSource,
    /// Kalibrert restforsinkelse i ms. Trekkes fra `PitchFrame.t` én gang, i `ScoringSession`.
    pub latency_ms: f64,
    /// False når mobilen har mistet forbindelsen (vises grå).
    pub connected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum GameMode {
    Duel,
    Teams,
    PassTheMic,
    Tournament,
    SingAlong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum Difficulty {
    /// ±2 halvtoner
    Easy,
    /// ±1 halvtone
    Medium,
    /// ±0,5 halvtone
    Hard,
}

/// Hva mobilen skal vise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "screen", rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum PhoneScreen {
    Lobby,
    /// «Gjør deg klar, du synger snart».
    Waiting { message: String },
    /// Mobilen skal sende frames. `sing_along` = alle synger sammen.
    Singing { song_title: String, sing_along: bool },
    Result { score: u32, title: String, place: Option<u32> },
}

/// Ny tilkobling for en spiller som allerede har vært med.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct Rejoin {
    pub player_id: String,
    pub key: String,
}

/// Mobil → vert.
///
/// **Verten stoler ikke på avsenderfelt fra mobilen.** Over reléet vet verten hvilken
/// tilkobling (`conn`) en melding kom fra; `PitchFrame.player_id` i `Frames` skal
/// overskrives med spilleren verten har knyttet til `conn`, og frames fra en `conn`
/// uten spiller forkastes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum ClientMessage {
    Join {
        protocol_version: u32,
        name: String,
        color: String,
        avatar: String,
        /// Satt ved ny tilkobling, så spilleren beholder plassen sin. Verten godtar
        /// det bare når `key` er lik `rejoin_key` den delte ut i `Welcome`.
        rejoin: Option<Rejoin>,
    },
    /// Klokkesynk: mobilens egen tid når pingen ble sendt.
    Ping { id: u32, client_sent: f64 },
    /// Ca. 5 frames per pakke, ca. 10 pakker i sekundet.
    Frames { frames: Vec<PitchFrame> },
}

/// Vert → mobil.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum ServerMessage {
    /// `rejoin_key` er hemmelig for denne mobilen. Den lagres lokalt og sendes i
    /// `Join.rejoin` ved ny tilkobling, så ingen andre kan ta over plassen.
    Welcome { protocol_version: u32, player: Player, rejoin_key: String },
    /// Svar på [`ClientMessage::Ping`]. `host_time` er vertens sangklokke da pingen kom fram.
    Pong { id: u32, client_sent: f64, host_time: f64 },
    State { screen: PhoneScreen },
    /// Start om `starts_in_ms`; mål støygulv de første `noise_calibration_ms`.
    Arm { starts_in_ms: f64, noise_calibration_ms: f64 },
    /// Avvist av verten eller reléet. Mobilen slår opp norsk tekst for `code` i `content/`.
    Rejected { code: RejectCode },
    /// Fra reléet: storskjermen er borte (`false`) eller tilbake (`true`).
    HostStatus { connected: bool },
}


// ---------------------------------------------------------------------------
// Rust-kjernen → storskjermen (Tauri-hendelser). Storskjermen regner ingenting,
// den tegner bare det disse hendelsene sier («det du ser er det du får poeng for»).
// ---------------------------------------------------------------------------

/// Tauri-hendelsesnavnet alle [`HostEvent`] sendes på.
pub const HOST_EVENT: &str = "salmestar://host";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum NoteKind {
    Normal,
    Golden,
    Freestyle,
    Rap,
    GoldenRap,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct NoteView {
    pub start_ms: f64,
    pub end_ms: f64,
    /// MIDI-tone (UltraStar-tone + 60).
    pub midi: i32,
    pub kind: NoteKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct LineView {
    pub start_ms: f64,
    pub end_ms: f64,
    pub notes: Vec<NoteView>,
}

/// Det storskjermen trenger for å tegne en sang. `tracks` har én stemme, eller to ved duett.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct SongView {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: f64,
    /// Tema-id fra salmestar.json, f.eks. "vinter-stjernehimmel".
    pub theme: String,
    pub tracks: Vec<Vec<LineView>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum LineRating {
    Poor,
    Ok,
    Good,
    Great,
    Perfect,
}

/// Hvem som synger hvilken stemme i runden.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct Lane {
    pub player: Player,
    pub track_index: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub struct PlayerResult {
    pub player_id: String,
    pub score: u32,
    /// Tittel fra content/titles.nb.json, f.eks. «Korist».
    pub title: String,
}

/// Rust-kjernen → storskjermen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "packages/protocol/src/generated/")]
pub enum HostEvent {
    SongLoaded { song: SongView, lanes: Vec<Lane> },
    /// Sangklokka, ca. 60 ganger i sekundet mens sangen spilles.
    Tick { song_ms: f64 },
    /// Tonen som skal tegnes for en spiller (oktav allerede flyttet inn i notebjelken).
    Pitch { player_id: String, song_ms: f64, midi: Option<f32>, hit: bool },
    Score { player_id: String, score: u32, combo: u32 },
    LineRated { player_id: String, line_index: u32, rating: LineRating },
    /// Kommentatoren reagerer. `event` er en nøkkel i content/commentary.nb.json.
    Commentary { event: String },
    Finished { results: Vec<PlayerResult> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_frame_json_shape_is_stable() {
        let f = PitchFrame { player_id: "p1".into(), t: 1234.5, midi: Some(69.0), clarity: 0.9, rms: 0.1 };
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(json, r#"{"playerId":"p1","t":1234.5,"midi":69.0,"clarity":0.9,"rms":0.1}"#);
    }

    #[test]
    fn client_message_is_tagged_with_type() {
        let m = ClientMessage::Ping { id: 3, client_sent: 10.0 };
        assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"type":"ping","id":3,"clientSent":10.0}"#);
        let back: ClientMessage = serde_json::from_str(r#"{"type":"ping","id":3,"clientSent":10.0}"#).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn host_event_tick_shape() {
        let e = HostEvent::Tick { song_ms: 12.5 };
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"type":"tick","songMs":12.5}"#);
    }

    #[test]
    fn mic_source_host_shape() {
        let s = MicSource::Host { device: "Qu-5".into(), channel: 2 };
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"kind":"host","device":"Qu-5","channel":2}"#);
    }
}
