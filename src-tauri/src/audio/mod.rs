//! Lyd i Rust (arbeidsstrøm D): avspilling, hovedklokke og vertens mikrofoner.
//!
//! - `decode`  symphonia: ogg, mp3 og wav → stereo f32 (fra Encore, MIT)
//! - `clock`   vertstid, cpal-tidsstempler → vertstid, og sangklokka (`SongClock`)
//! - `player`  `Renderer` fyller utgangsbufferet og publiserer klokka
//! - `pitch`   2048-vindu / 20 ms hopp / `PitchDetector` → tonehøyderammer
//! - `format`  sampleformater (f32, i16, u16, i32, f64) til og fra f32 i callbackene
//! - `output`  lydutgangen og oppsynet som oppdager at den forsvinner
//! - `input`   enheter, kanalvalg og `PitchFrame`-er med `t` i sangklokka
//! - `ticker`  `HostEvent::Tick` ca. 60 ganger i sekundet
//! - `engine`  `AudioEngine`, håndtaket resten av appen bruker
//!
//! **Hovedklokka.** Utgangs-callbacken publiserer for hvert buffer «posisjon X lyder i
//! høyttaleren til vertstid Y», der Y regnes fra cpals avspillingstidsstempel (som inkluderer
//! enhetens utgangsforsinkelse). `SongClock::song_ms_at(host_ns)` gir posisjonen til enhver
//! vertstid. Mikrofonrammer får `t` ved å slå opp tidspunktet cpal sier lyden ble fanget.
//!
//! **Koordinatoren kobler** `AudioEngine::frames()` (kanal med `PitchFrame`) til poengøkta.
//! `t` er sangklokka ved *fangsten* av lyden, uten at spillerens `latency_ms` er trukket fra.

pub mod clock;
pub mod decode;
pub mod engine;
pub mod format;
pub mod input;
pub mod output;
pub mod pitch;
pub mod player;
pub mod ticker;

#[cfg(test)]
mod alloc_guard;
#[cfg(test)]
mod end_to_end;

pub use engine::{AudioEngine, AudioStatus, SongInfo};
pub use input::InputDeviceInfo;

use salmestar_protocol::HOST_EVENT;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

/// Tauri-tilstanden. Motoren startes ved første bruk, siden den trenger `AppHandle` for å
/// sende `HostEvent`-er.
#[derive(Default)]
pub struct AudioState {
    engine: Mutex<Option<Arc<AudioEngine>>>,
}

impl AudioState {
    /// Motoren, startet hvis den ikke er det. Koordinatoren bruker denne for å hente
    /// `frames()` og `clock()`.
    pub fn engine(&self, app: &AppHandle) -> Result<Arc<AudioEngine>, String> {
        let mut guard = self.engine.lock().map_err(|_| "Lydmotoren er låst".to_string())?;
        if let Some(e) = guard.as_ref() {
            return Ok(Arc::clone(e));
        }
        let app = app.clone();
        let sink: ticker::EventSink = Arc::new(move |event| {
            let _ = app.emit(HOST_EVENT, &event);
        });
        let engine = Arc::new(AudioEngine::new(sink).map_err(|e| format!("{e:#}"))?);
        *guard = Some(Arc::clone(&engine));
        Ok(engine)
    }
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
pub fn audio_list_inputs(app: AppHandle, state: State<'_, AudioState>) -> Result<Vec<InputDeviceInfo>, String> {
    state.engine(&app)?.list_inputs().map_err(err)
}

#[tauri::command]
pub async fn audio_load_song(
    app: AppHandle,
    state: State<'_, AudioState>,
    path: String,
) -> Result<SongInfo, String> {
    let engine = state.engine(&app)?;
    // Dekoding tar noen hundre ms og skal ikke blokkere kommandotråden.
    tauri::async_runtime::spawn_blocking(move || engine.load_song(&PathBuf::from(path)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)
}

#[tauri::command]
pub fn audio_play(app: AppHandle, state: State<'_, AudioState>) -> Result<(), String> {
    state.engine(&app)?.play().map_err(err)
}

#[tauri::command]
pub fn audio_pause(app: AppHandle, state: State<'_, AudioState>) -> Result<(), String> {
    state.engine(&app)?.pause();
    Ok(())
}

#[tauri::command]
pub fn audio_stop(app: AppHandle, state: State<'_, AudioState>) -> Result<(), String> {
    state.engine(&app)?.stop();
    Ok(())
}

#[tauri::command]
pub fn audio_seek(app: AppHandle, state: State<'_, AudioState>, ms: f64) -> Result<(), String> {
    state.engine(&app)?.seek(ms).map_err(err)
}

#[tauri::command]
pub fn audio_status(app: AppHandle, state: State<'_, AudioState>) -> Result<AudioStatus, String> {
    Ok(state.engine(&app)?.status())
}

/// Åpner en vertsmikrofon: enhet (`""` = standard) og kanal 1–N for en spiller.
#[tauri::command]
pub fn audio_open_input(
    app: AppHandle,
    state: State<'_, AudioState>,
    player_id: String,
    device_id: String,
    channel: u16,
) -> Result<(), String> {
    state.engine(&app)?.open_input(&player_id, &device_id, channel).map_err(err)
}

#[tauri::command]
pub fn audio_close_input(app: AppHandle, state: State<'_, AudioState>, player_id: String) -> Result<(), String> {
    state.engine(&app)?.close_input(&player_id);
    Ok(())
}
