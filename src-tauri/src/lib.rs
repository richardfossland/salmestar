//! Vertsappen. Moduler som kommer (se docs/AGENTS.md):
//! - `audio/`   lydkort (cpal), avspilling (symphonia), tonehøyde  – agent D
//! - `server/`  axum: HTTPS/HTTP, mobiltransport, klokkesynk         – agent A/E
//! - `library`  import og sangbibliotek                              – agent F

pub mod audio;

use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: &'static str,
    protocol_version: u32,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo { version: env!("CARGO_PKG_VERSION"), protocol_version: salmestar_protocol::PROTOCOL_VERSION }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(audio::AudioState::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            audio::audio_list_inputs,
            audio::audio_load_song,
            audio::audio_play,
            audio::audio_pause,
            audio::audio_stop,
            audio::audio_seek,
            audio::audio_status,
            audio::audio_open_input,
            audio::audio_close_input,
        ])
        .run(tauri::generate_context!())
        .expect("SalmeStar kunne ikke starte");
}
