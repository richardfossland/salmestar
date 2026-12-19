// Kilde: Encore (https://github.com/lagmoellertim/encore), `crates/encore-audio/src/decode.rs`,
// commit 8223b56. MIT-lisens, © 2026 Tim-Luca Lagmöller. Se THIRD_PARTY_NOTICES.md.
// Endringer i SalmeStar: `SongAudio`/`decode_file` er nye (hele filen dekodes til minnet som
// stereo f32); `probe_audio`, `open_audio_track`, `next_decoded` og `push_stereo` er
// uendret bortsett fra at `pub(crate)` er byttet med `pub(super)` og at feltet
// `AudioTrack::channels` er fjernet (ubrukt).
//! The Symphonia glue every decode path shares: probing, picking the audio track, making its
//! decoder, and reading decoded packets out as interleaved `f32`.
//!
//! Symphonia 0.6 decodes to float without clamping, so loud masters whose peaks pass full scale
//! (1.5 to 1.8 is common) reach the engine unclipped; 0.5 hard-clipped MP3 and Vorbis at ±1.0.

use anyhow::{Context, Result};
use std::path::Path;
use symphonia::core::audio::GenericAudioBufferRef;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Probes a file's format from its content first, with no hint, so a file that carries the wrong
/// extension (some sources serve AAC in MP4 under a `.mp3` name) is read as what it is.
/// Only when the content doesn't settle it is the extension tried, which keeps every file that
/// played before playing: an MP3 with junk before its first frame is one of those.
pub(super) fn probe_audio<F>(path: &Path, open: F) -> Result<Box<dyn FormatReader + 'static>>
where
    F: Fn() -> Result<MediaSourceStream<'static>>,
{
    let probe = symphonia::default::get_probe();
    if let Ok(format) = probe.probe(
        &Hint::new(),
        open()?,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        return Ok(format);
    }
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    probe
        .probe(
            &hint,
            open()?,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .with_context(|| format!("Failed to probe audio format: {:?}", path))
}

/// The first audio track with a known codec, and a decoder for it.
pub(super) struct AudioTrack {
    pub id: u32,
    pub sample_rate: Option<u32>,
    /// Frames in the track, when the container says.
    pub frames: Option<u64>,
    pub decoder: Box<dyn AudioDecoder>,
}

pub(super) fn open_audio_track(format: &dyn FormatReader, path: &Path) -> Result<AudioTrack> {
    let track = format
        .first_track_known_codec(TrackType::Audio)
        .ok_or_else(|| anyhow::anyhow!("No valid audio track found in {:?}", path))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| anyhow::anyhow!("No valid audio track found in {:?}", path))?;
    // Gapless stays off, as with Symphonia 0.5: trimming the encoder delay would move every MP3
    // song by about 25 ms against its notes.
    let options = AudioDecoderOptions::default().gapless(false);
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &options)
        .with_context(|| "Failed to create audio decoder")?;
    Ok(AudioTrack {
        id: track.id,
        sample_rate: params.sample_rate,
        frames: track.num_frames,
        decoder,
    })
}

/// What reading the next packet of a track gave.
pub(super) enum Next<'a> {
    Audio(GenericAudioBufferRef<'a>),
    /// A packet that failed to decode; the stream goes on after it.
    Skipped,
    End,
}

/// Reads and decodes the track's next packet, resetting the decoder when the format asks.
/// End of stream and unrecoverable errors both end it.
pub(super) fn next_decoded<'a>(
    format: &mut dyn FormatReader,
    track: &'a mut AudioTrack,
) -> Next<'a> {
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Err(Error::ResetRequired) => {
                track.decoder.reset();
                continue;
            }
            Ok(None) | Err(_) => return Next::End,
        };
        if packet.track_id != track.id {
            continue;
        }
        return match track.decoder.decode(&packet) {
            Ok(decoded) => Next::Audio(decoded),
            Err(_) => Next::Skipped,
        };
    }
}

/// Appends a decoded buffer to `out` as interleaved stereo, after dropping its first `skip`
/// frames: mono is doubled, channels past the second are left out. `scratch` holds the buffer's
/// own interleaved samples, reused between calls. Returns the frames it skipped.
pub(super) fn push_stereo(
    decoded: &GenericAudioBufferRef<'_>,
    scratch: &mut Vec<f32>,
    skip: usize,
    out: &mut Vec<f32>,
) -> usize {
    let channels = decoded.spec().channels().count();
    if channels == 0 {
        return 0;
    }
    decoded.copy_to_vec_interleaved(scratch);
    let frames = scratch.len() / channels;
    let skipped = skip.min(frames);
    let rest = &scratch[skipped * channels..];
    match channels {
        2 => out.extend_from_slice(rest),
        _ => {
            for frame in rest.chunks_exact(channels) {
                out.push(frame[0]);
                out.push(frame.get(1).copied().unwrap_or(frame[0]));
            }
        }
    }
    skipped
}

/// En hel sang dekodet til minnet: interleaved stereo `f32` i filens egen samplerate.
/// Utgangen resampler i sanntid, så filen trenger ikke omsamples ved lasting.
#[derive(Debug)]
pub struct SongAudio {
    pub sample_rate: u32,
    /// Interleaved L, R.
    pub samples: Vec<f32>,
}

impl SongAudio {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn duration_ms(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64 * 1000.0
    }
}

/// Dekoder en lydfil (ogg/vorbis, mp3 eller wav) til stereo `f32`.
pub fn decode_file(path: &Path) -> Result<SongAudio> {
    let open = || -> Result<MediaSourceStream<'static>> {
        let file = std::fs::File::open(path).with_context(|| format!("Kunne ikke åpne {path:?}"))?;
        Ok(MediaSourceStream::new(Box::new(file), Default::default()))
    };
    let mut format = probe_audio(path, open)?;
    let mut track = open_audio_track(format.as_ref(), path)?;
    let sample_rate = track.sample_rate.context("Lydfilen oppgir ikke samplerate")?;
    let mut samples: Vec<f32> = Vec::new();
    if let Some(frames) = track.frames {
        samples.reserve(frames as usize * 2);
    }
    let mut scratch: Vec<f32> = Vec::new();
    loop {
        match next_decoded(format.as_mut(), &mut track) {
            Next::Audio(decoded) => {
                push_stereo(&decoded, &mut scratch, 0, &mut samples);
            }
            Next::Skipped => {}
            Next::End => break,
        }
    }
    anyhow::ensure!(!samples.is_empty(), "Lydfilen {path:?} inneholdt ingen lyd");
    Ok(SongAudio { sample_rate, samples })
}
