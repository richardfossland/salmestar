//! Vertsappen. Moduler som kommer (se docs/AGENTS.md):
//! - `audio/`   lydkort (cpal), avspilling (symphonia), tonehøyde  – agent D
//! - `server/`  axum: HTTPS/HTTP, mobiltransport, klokkesynk         – agent A/E
//! - `library`  import og sangbibliotek                              – agent F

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
        .invoke_handler(tauri::generate_handler![app_info])
        .run(tauri::generate_context!())
        .expect("SalmeStar kunne ikke starte");
}
