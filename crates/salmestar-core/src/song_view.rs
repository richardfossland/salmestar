//! `SongView` for storskjermen, laget fra encore `Song`.

use encore_core::{NoteType, Song};
use salmestar_protocol::{LineView, NoteKind, NoteView, SongView};

/// UltraStar-tone 0 = C4 = MIDI 60.
pub const ULTRASTAR_TO_MIDI: i32 = 60;

fn note_kind(t: NoteType) -> NoteKind {
    match t {
        NoteType::Regular => NoteKind::Normal,
        NoteType::Golden => NoteKind::Golden,
        NoteType::Freestyle => NoteKind::Freestyle,
        NoteType::Rap => NoteKind::Rap,
        NoteType::RapGolden => NoteKind::GoldenRap,
    }
}

/// `tracks` har én stemme per `SongPart` (to ved duett). `id` og `theme` kommer fra `salmestar.json`.
pub fn song_view(song: &Song, id: &str, theme: &str) -> SongView {
    SongView {
        id: id.to_string(),
        title: song.header.title.clone(),
        artist: song.header.artist.clone(),
        duration_ms: song.total_duration_ms,
        theme: theme.to_string(),
        tracks: song
            .parts
            .iter()
            .map(|part| {
                part.lines
                    .iter()
                    .map(|line| LineView {
                        start_ms: line.start_ms,
                        end_ms: line.end_ms,
                        notes: line
                            .notes
                            .iter()
                            .map(|n| NoteView {
                                start_ms: n.start_ms,
                                end_ms: n.end_ms,
                                midi: n.pitch + ULTRASTAR_TO_MIDI,
                                kind: note_kind(n.note_type),
                                text: n.lyric.clone(),
                            })
                            .collect(),
                    })
                    .collect()
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encore_core::parse_ultrastar_txt;

    #[test]
    fn maps_pitch_kind_and_times() {
        let song = parse_ultrastar_txt(
            "#TITLE:T\n#ARTIST:A\n#MP3:a.wav\n#BPM:120\n#GAP:1000\n: 0 4 0 Do\n* 4 4 12 re\nR 8 4 3 rap\nF 12 4 0 fri\nG 16 4 0 gr\n- 20\n: 20 4 -5 lav\nE\n",
        )
        .unwrap();
        let v = song_view(&song, "t", "tema");
        assert_eq!(
            (
                v.id.as_str(),
                v.title.as_str(),
                v.artist.as_str(),
                v.theme.as_str()
            ),
            ("t", "T", "A", "tema")
        );
        assert_eq!(v.tracks.len(), 1);
        let lines = &v.tracks[0];
        assert_eq!(lines.len(), 2);
        let n = &lines[0].notes;
        assert_eq!(n[0].midi, 60);
        assert_eq!(n[1].midi, 72);
        assert_eq!(
            n.iter().map(|x| x.kind).collect::<Vec<_>>(),
            vec![
                NoteKind::Normal,
                NoteKind::Golden,
                NoteKind::Rap,
                NoteKind::Freestyle,
                NoteKind::GoldenRap
            ]
        );
        assert_eq!((n[0].start_ms, n[0].end_ms), (1000.0, 1500.0));
        assert_eq!(lines[1].notes[0].midi, 55);
        assert_eq!(lines[0].start_ms, 1000.0);
        assert_eq!(lines[0].end_ms, 1000.0 + 20.0 * 125.0);
        assert_eq!(v.duration_ms, song.total_duration_ms);
    }

    #[test]
    fn duet_gives_two_tracks() {
        let song = parse_ultrastar_txt(
            "#TITLE:T\n#ARTIST:A\n#MP3:a.wav\n#BPM:120\n#GAP:0\nP1\n: 0 4 0 a\n- 4\nP2\n: 4 4 2 b\nE\n",
        )
        .unwrap();
        let v = song_view(&song, "d", "t");
        assert_eq!(v.tracks.len(), 2);
        assert_eq!(v.tracks[1][0].notes[0].midi, 62);
    }
}
