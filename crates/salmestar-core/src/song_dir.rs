//! Leser en sangmappe: `song.txt` (UltraStar, uendret) + `salmestar.json`. Bare det nødvendige;
//! import, zip og rettighetsskjema hører til biblioteket (strøm F).

use std::path::{Path, PathBuf};

use encore_core::{ParseError, Song};
use salmestar_protocol::SongView;

use crate::meta::{MetaError, SalmeStarMeta};
use crate::song_view::song_view;

#[derive(Debug, thiserror::Error)]
pub enum SongDirError {
    #[error("kunne ikke lese {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("song.txt: {0}")]
    Song(#[from] ParseError),
    #[error(transparent)]
    Meta(#[from] MetaError),
    #[error("lydfila {0} finnes ikke")]
    MissingAudio(PathBuf),
}

#[derive(Debug, Clone)]
pub struct LoadedSong {
    pub dir: PathBuf,
    pub song: Song,
    pub meta: SalmeStarMeta,
    pub warnings: Vec<String>,
}

impl LoadedSong {
    pub fn audio_path(&self) -> PathBuf {
        self.dir.join(&self.song.header.mp3)
    }

    pub fn view(&self) -> SongView {
        song_view(&self.song, &self.meta.id, &self.meta.theme)
    }
}

pub fn load_song_dir(dir: impl AsRef<Path>) -> Result<LoadedSong, SongDirError> {
    let dir = dir.as_ref();
    let (song, warnings) = encore_core::import(dir.join("song.txt"))?;
    let meta_path = dir.join("salmestar.json");
    let json = std::fs::read_to_string(&meta_path).map_err(|source| SongDirError::Io {
        path: meta_path,
        source,
    })?;
    let meta = SalmeStarMeta::from_json(&json)?;
    let loaded = LoadedSong {
        dir: dir.to_path_buf(),
        song,
        meta,
        warnings,
    };
    let audio = loaded.audio_path();
    if !audio.is_file() {
        return Err(SongDirError::MissingAudio(audio));
    }
    Ok(loaded)
}
