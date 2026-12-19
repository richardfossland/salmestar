//! Poengreglene til SalmeStar, prøvd mot syntetiske sanger og `FakeSinger`.

use std::path::PathBuf;

use encore_core::{parse_ultrastar_txt, Song};
use salmestar_core::fake_singer::FakeSinger;
use salmestar_core::{load_song_dir, ScoringSession, SessionError, Titles};
use salmestar_protocol::{
    Difficulty, GameMode, HostEvent, Lane, LineRating, MicSource, PitchFrame, Player,
};

fn songs_dev(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../songs-dev")
        .join(name)
}

fn song(name: &str) -> Song {
    load_song_dir(songs_dev(name)).unwrap().song
}

fn player(id: &str, latency_ms: f64) -> Player {
    Player {
        id: id.into(),
        name: id.into(),
        color: "#1d4ed8".into(),
        avatar: "orgel".into(),
        source: MicSource::Phone,
        latency_ms,
        connected: true,
    }
}

fn lane(id: &str, track_index: u32) -> Lane {
    Lane {
        player: player(id, 0.0),
        track_index,
    }
}

fn session(song: &Song, lanes: &[Lane], difficulty: Difficulty, mode: GameMode) -> ScoringSession {
    ScoringSession::new(song.clone(), lanes, difficulty, mode, Titles::builtin()).unwrap()
}

/// Mater rammene i tidsrekkefølge (som de ville kommet fra flere mikrofoner) og avslutter.
fn run(s: &mut ScoringSession, mut frames: Vec<PitchFrame>) -> Vec<HostEvent> {
    frames.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap());
    let mut events = Vec::new();
    for f in &frames {
        events.extend(s.process_frame(f));
    }
    events.extend(s.finish());
    events
}

fn final_score(events: &[HostEvent], player: &str) -> u32 {
    events
        .iter()
        .find_map(|e| match e {
            HostEvent::Finished { results } => results
                .iter()
                .find(|r| r.player_id == player)
                .map(|r| r.score),
            _ => None,
        })
        .expect("Finished mangler")
}

/// Én spiller synger hele sangen alene på stemme 0.
fn solo(song: &Song, singer: FakeSinger, difficulty: Difficulty) -> u32 {
    let mut s = session(song, &[lane("p1", 0)], difficulty, GameMode::Duel);
    let events = run(&mut s, singer.frames(song, 0, "p1"));
    final_score(&events, "p1")
}

fn perfect() -> FakeSinger {
    FakeSinger {
        accuracy: 1.0,
        ..Default::default()
    }
}

const ALL_SONGS: [&str; 3] = ["skala-test", "duett-test", "blandet-test"];

#[test]
fn perfect_accuracy_gives_at_least_9500_on_every_song_and_difficulty() {
    for name in ALL_SONGS {
        let song = song(name);
        for difficulty in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
            let score = solo(&song, perfect(), difficulty);
            assert!(score >= 9500, "{name} {difficulty:?}: {score}");
            assert!(score <= 10_000);
        }
    }
}

#[test]
fn a_singer_who_enters_up_to_80_ms_late_still_scores_9500() {
    // 80 ms slingringsmonn: sene innsatser straffes ikke hardt.
    for name in ALL_SONGS {
        let song = song(name);
        for late_ms in [0.0, 40.0, 80.0] {
            let score = solo(
                &song,
                FakeSinger {
                    late_ms,
                    ..perfect()
                },
                Difficulty::Hard,
            );
            assert!(score >= 9500, "{name} late {late_ms}: {score}");
        }
    }
}

#[test]
fn accuracy_zero_gives_under_2000_without_rap() {
    for name in ["skala-test", "duett-test"] {
        let song = song(name);
        for difficulty in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
            let score = solo(
                &song,
                FakeSinger {
                    accuracy: 0.0,
                    ..Default::default()
                },
                difficulty,
            );
            assert!(score < 2000, "{name} {difficulty:?}: {score}");
        }
    }
}

#[test]
fn rap_only_needs_a_voice_so_accuracy_zero_still_scores_the_rap_share() {
    // «blandet-test» har 28 av 96 vektede beats i rap. Bom på tonene gir altså ca. 28/96 av 9000.
    let song = song("blandet-test");
    let score = solo(
        &song,
        FakeSinger {
            accuracy: 0.0,
            ..Default::default()
        },
        Difficulty::Hard,
    );
    assert!((1500..3500).contains(&score), "{score}");
}

#[test]
fn octave_shifts_give_the_same_points() {
    for name in ALL_SONGS {
        let song = song(name);
        let base = solo(&song, perfect(), Difficulty::Hard);
        for shift in [-12, 12] {
            let shifted = solo(
                &song,
                FakeSinger {
                    octave_shift: shift,
                    ..perfect()
                },
                Difficulty::Hard,
            );
            assert_eq!(shifted, base, "{name}: oktav {shift}");
        }
    }
}

#[test]
fn a_duet_is_scored_for_two_players_on_their_own_part() {
    let song = song("duett-test");
    assert!(song.is_duet);
    let lanes = [lane("p1", 0), lane("p2", 1)];
    let mut s = session(&song, &lanes, Difficulty::Medium, GameMode::Duel);
    let mut frames = perfect().frames(&song, 0, "p1");
    frames.extend(
        FakeSinger {
            seed: 7,
            ..perfect()
        }
        .frames(&song, 1, "p2"),
    );
    let events = run(&mut s, frames);
    let (a, b) = (final_score(&events, "p1"), final_score(&events, "p2"));
    assert!(a >= 9500 && b >= 9500, "{a} {b}");
    // Hver spiller har egne Pitch-, Score- og LineRated-hendelser.
    for id in ["p1", "p2"] {
        assert!(events
            .iter()
            .any(|e| matches!(e, HostEvent::Score { player_id, .. } if player_id == id)));
        assert!(events
            .iter()
            .any(|e| matches!(e, HostEvent::LineRated { player_id, .. } if player_id == id)));
        assert!(events
            .iter()
            .any(|e| matches!(e, HostEvent::Pitch { player_id, .. } if player_id == id)));
    }
}

#[test]
fn in_a_duet_a_player_is_not_scored_on_the_other_part() {
    // p2 synger p1 sin stemme, men er satt opp på stemme 1: nesten alt blir bom.
    let song = song("duett-test");
    let lanes = [lane("p1", 0), lane("p2", 1)];
    let mut s = session(&song, &lanes, Difficulty::Hard, GameMode::Duel);
    let mut frames = perfect().frames(&song, 0, "p1");
    frames.extend(perfect().frames(&song, 0, "p2"));
    let events = run(&mut s, frames);
    assert!(final_score(&events, "p1") >= 9500);
    assert!(
        final_score(&events, "p2") < 4000,
        "{}",
        final_score(&events, "p2")
    );
}

#[test]
fn sing_along_with_a_good_and_a_bad_mic_scores_at_least_the_good_one_alone() {
    let song = song("skala-test");
    let good = perfect().frames(&song, 0, "good");
    let bad = FakeSinger {
        accuracy: 0.0,
        seed: 9,
        ..Default::default()
    }
    .frames(&song, 0, "bad");

    let mut alone = session(
        &song,
        &[lane("good", 0)],
        Difficulty::Medium,
        GameMode::SingAlong,
    );
    let alone_score = final_score(&run(&mut alone, good.clone()), "good");

    let lanes = [lane("good", 0), lane("bad", 0)];
    let mut together = session(&song, &lanes, Difficulty::Medium, GameMode::SingAlong);
    let mut frames = good;
    frames.extend(bad);
    let events = run(&mut together, frames);
    let (g, b) = (final_score(&events, "good"), final_score(&events, "bad"));
    assert!(g >= alone_score, "sammen {g} mot alene {alone_score}");
    assert!(alone_score >= 9500);
    // Felles poengsum og felles tittel.
    assert_eq!(g, b);
    let titles: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            HostEvent::Finished { results } => {
                Some(results.iter().map(|r| r.title.clone()).collect::<Vec<_>>())
            }
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(titles.len(), 2);
    assert_eq!(titles[0], titles[1]);
}

#[test]
fn sing_along_takes_the_best_mic_per_frame_even_when_the_good_one_is_not_always_the_same() {
    // To mikrofoner som hver treffer halvparten, forskjøvet mot hverandre: sammen dekker de mer enn hver for seg.
    let song = song("skala-test");
    let a = FakeSinger {
        accuracy: 0.5,
        seed: 3,
        ..Default::default()
    }
    .frames(&song, 0, "a");
    let b = FakeSinger {
        accuracy: 0.5,
        seed: 5,
        ..Default::default()
    }
    .frames(&song, 0, "b");
    let solo_a = {
        let mut s = session(
            &song,
            &[lane("a", 0)],
            Difficulty::Medium,
            GameMode::SingAlong,
        );
        final_score(&run(&mut s, a.clone()), "a")
    };
    let solo_b = {
        let mut s = session(
            &song,
            &[lane("b", 0)],
            Difficulty::Medium,
            GameMode::SingAlong,
        );
        final_score(&run(&mut s, b.clone()), "b")
    };
    let mut s = session(
        &song,
        &[lane("a", 0), lane("b", 0)],
        Difficulty::Medium,
        GameMode::SingAlong,
    );
    let mut frames = a;
    frames.extend(b);
    let together = final_score(&run(&mut s, frames), "a");
    assert!(
        together >= solo_a.max(solo_b),
        "sammen {together}, alene {solo_a} og {solo_b}"
    );
}

#[test]
fn sing_along_with_different_input_latencies_still_scores_well() {
    let song = song("skala-test");
    let lanes = [
        Lane {
            player: player("fast", 30.0),
            track_index: 0,
        },
        Lane {
            player: player("slow", 120.0),
            track_index: 0,
        },
    ];
    let mut s = session(&song, &lanes, Difficulty::Medium, GameMode::SingAlong);
    let mut frames = shift_t(perfect().frames(&song, 0, "fast"), 30.0);
    frames.extend(shift_t(perfect().frames(&song, 0, "slow"), 120.0));
    let score = final_score(&run(&mut s, frames), "fast");
    assert!(score >= 9500, "{score}");
}

fn shift_t(frames: Vec<PitchFrame>, ms: f64) -> Vec<PitchFrame> {
    frames
        .into_iter()
        .map(|f| PitchFrame { t: f.t + ms, ..f })
        .collect()
}

fn shift_pitch(frames: Vec<PitchFrame>, semitones: f32) -> Vec<PitchFrame> {
    frames
        .into_iter()
        .map(|f| PitchFrame {
            midi: f.midi.map(|m| m + semitones),
            ..f
        })
        .collect()
}

#[test]
fn difficulty_sets_the_tolerance_in_fractions_of_a_semitone() {
    let song = song("skala-test");
    let score_with = |offset: f32, d: Difficulty| {
        let mut s = session(&song, &[lane("p1", 0)], d, GameMode::Duel);
        let frames = shift_pitch(perfect().frames(&song, 0, "p1"), offset);
        final_score(&run(&mut s, frames), "p1")
    };
    // 0,7 halvtone ved siden av (±0,15 støy): Lett og Middels tar den, Vanskelig ikke.
    assert!(score_with(0.7, Difficulty::Easy) >= 9500);
    assert!(score_with(0.7, Difficulty::Medium) >= 9500);
    assert!(score_with(0.7, Difficulty::Hard) < 2000);
    // 1,6 halvtone ved siden av: bare Lett.
    assert!(score_with(1.6, Difficulty::Easy) >= 9500);
    assert!(score_with(1.6, Difficulty::Medium) < 2000);
    // 0,3 halvtone ved siden av: alle.
    assert!(score_with(0.3, Difficulty::Hard) >= 9500);
    // 2,6 halvtone ved siden av: ingen.
    assert!(score_with(2.6, Difficulty::Easy) < 2000);
    // Negativ avvik teller likt.
    assert!(score_with(-0.7, Difficulty::Hard) < 2000);
    assert!(score_with(-0.7, Difficulty::Medium) >= 9500);
}

#[test]
fn latency_is_subtracted_from_the_frame_time() {
    let song = song("skala-test");
    let frames = perfect().frames(&song, 0, "p1");
    let delayed = shift_t(frames.clone(), 150.0);

    let mut right = ScoringSession::new(
        song.clone(),
        &[Lane {
            player: player("p1", 150.0),
            track_index: 0,
        }],
        Difficulty::Hard,
        GameMode::Duel,
        Titles::builtin(),
    )
    .unwrap();
    let good = final_score(&run(&mut right, delayed.clone()), "p1");

    let mut ignored = session(&song, &[lane("p1", 0)], Difficulty::Hard, GameMode::Duel);
    let bad = final_score(&run(&mut ignored, delayed.clone()), "p1");

    assert!(good >= 9500, "{good}");
    assert!(bad < good, "uten forsinkelsesfratrekk {bad} mot {good}");

    // Og kalibrering underveis: set_latency før første ramme gir samme som å lage økta med den.
    let mut late_cal = session(&song, &[lane("p1", 0)], Difficulty::Hard, GameMode::Duel);
    late_cal.set_latency("p1", 150.0);
    assert_eq!(final_score(&run(&mut late_cal, delayed), "p1"), good);
}

#[test]
fn pitch_events_are_in_the_song_clock_and_in_the_note_octave() {
    let song = song("skala-test");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let frames = FakeSinger {
        octave_shift: -12,
        ..perfect()
    }
    .frames(&song, 0, "p1");
    let n = frames.len();
    let events = run(&mut s, frames);
    let pitches: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            HostEvent::Pitch {
                song_ms, midi, hit, ..
            } => Some((*song_ms, *midi, *hit)),
            _ => None,
        })
        .collect();
    assert_eq!(pitches.len(), n, "én Pitch per ramme");
    // Under den første noten (Do = MIDI 60, 1500–2000 ms) står tonen rundt 60, selv om det ble sunget i oktav 3.
    let during_first = pitches
        .iter()
        .find(|(t, m, h)| *t > 1700.0 && *t < 1900.0 && m.is_some() && *h)
        .unwrap();
    assert!(
        (during_first.1.unwrap() - 60.0).abs() < 1.0,
        "{during_first:?}"
    );
    // Stille foran sangen: ingen tone.
    assert!(pitches
        .iter()
        .filter(|(t, _, _)| *t < 1000.0)
        .all(|(_, m, h)| m.is_none() && !h));
}

#[test]
fn score_never_goes_down_and_every_scored_line_is_rated() {
    let song = song("skala-test");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let events = run(&mut s, FakeSinger::default().frames(&song, 0, "p1"));
    let scores: Vec<u32> = events
        .iter()
        .filter_map(|e| match e {
            HostEvent::Score { score, .. } => Some(*score),
            _ => None,
        })
        .collect();
    assert!(!scores.is_empty());
    assert!(scores.windows(2).all(|w| w[0] <= w[1]), "poengene gikk ned");
    assert_eq!(*scores.last().unwrap(), final_score(&events, "p1"));
    let mut rated: Vec<u32> = events
        .iter()
        .filter_map(|e| match e {
            HostEvent::LineRated { line_index, .. } => Some(*line_index),
            _ => None,
        })
        .collect();
    rated.sort();
    assert_eq!(rated, vec![0, 1, 2, 3], "hver linje rangeres én gang");
    assert!(matches!(events.last(), Some(HostEvent::Finished { .. })));
}

#[test]
fn line_ratings_reflect_how_well_the_line_was_hit() {
    let song = song("skala-test");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let events = run(&mut s, perfect().frames(&song, 0, "p1"));
    let ratings: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            HostEvent::LineRated { rating, .. } => Some(*rating),
            _ => None,
        })
        .collect();
    assert_eq!(ratings, vec![LineRating::Perfect; 4]);

    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let events = run(&mut s, Vec::new());
    let ratings: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            HostEvent::LineRated { rating, .. } => Some(*rating),
            _ => None,
        })
        .collect();
    assert_eq!(ratings, vec![LineRating::Poor; 4], "stille runde");
    assert_eq!(final_score(&events, "p1"), 0);
}

#[test]
fn finished_gives_titles_from_the_content_file() {
    let song = song("skala-test");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let events = run(&mut s, perfect().frames(&song, 0, "p1"));
    let Some(HostEvent::Finished { results }) = events.last() else {
        panic!()
    };
    assert_eq!(results[0].title, "Erkeengel");

    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let events = run(&mut s, Vec::new());
    let Some(HostEvent::Finished { results }) = events.last() else {
        panic!()
    };
    assert_eq!(results[0].title, "Kirkerotte");
}

#[test]
fn finish_is_idempotent_and_late_frames_are_ignored() {
    let song = song("skala-test");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let frames = perfect().frames(&song, 0, "p1");
    for f in &frames {
        s.process_frame(f);
    }
    assert!(!s.finish().is_empty());
    assert!(s.is_finished());
    assert!(s.finish().is_empty());
    assert!(s.process_frame(&frames[100]).is_empty());
}

#[test]
fn frames_from_unknown_players_are_ignored() {
    let song = song("skala-test");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let f = PitchFrame {
        player_id: "ukjent".into(),
        t: 2000.0,
        midi: Some(60.0),
        clarity: 0.9,
        rms: 0.2,
    };
    assert!(s.process_frame(&f).is_empty());
    assert_eq!(s.score_of("ukjent"), None);
}

#[test]
fn combo_counts_notes_over_80_percent_and_resets_on_a_miss() {
    let song = song("skala-test");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    run(&mut s, perfect().frames(&song, 0, "p1"));
    assert_eq!(s.max_combo_of("p1"), Some(16), "16 noter uten bom");
    assert_eq!(s.combo_of("p1"), Some(16));

    // Hver tredje note bom: combo blir aldri høyere enn 2.
    let notes: Vec<_> = song.parts[0]
        .lines
        .iter()
        .flat_map(|l| l.notes.iter())
        .collect();
    let mut frames = perfect().frames(&song, 0, "p1");
    for f in &mut frames {
        let idx = notes
            .iter()
            .position(|n| f.t >= n.start_ms && f.t < n.end_ms);
        if let (Some(i), Some(m)) = (idx, f.midi.as_mut()) {
            if i % 3 == 2 {
                *m += 4.0;
            }
        }
    }
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    run(&mut s, frames);
    assert_eq!(s.max_combo_of("p1"), Some(2));
}

fn inline_song(notes: &str) -> Song {
    parse_ultrastar_txt(&format!(
        "#TITLE:T\n#ARTIST:A\n#MP3:a.wav\n#BPM:120\n#GAP:0\n{notes}E\n"
    ))
    .unwrap()
}

fn sing_only(song: &Song, from_ms: f64, to_ms: f64) -> u32 {
    let mut frames = perfect().frames(song, 0, "p1");
    for f in &mut frames {
        if f.t < from_ms || f.t >= to_ms {
            f.midi = None;
            f.rms = 0.0;
            f.clarity = 0.0;
        }
    }
    let mut s = session(song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    final_score(&run(&mut s, frames), "p1")
}

#[test]
fn golden_notes_count_double_and_free_notes_count_nothing() {
    // Linje 1: vanlig note (0–2000 ms). Linje 2: gylden note, like lang (2500–4500 ms). Linje 3: fri note.
    let song = inline_song(": 0 16 0 a\n- 16\n* 20 16 2 b\n- 36\nF 40 16 0 c\n");
    // Bare den vanlige: 9000 × 1/3 = 3000 + linjebonus 500 (1000 delt på to linjer med poeng).
    let regular = sing_only(&song, 0.0, 2000.0);
    // Bare den gylne: 9000 × 2/3 = 6000 + 500.
    let golden = sing_only(&song, 2500.0, 4500.0);
    // Syng alt, også den frie noten.
    let all = sing_only(&song, 0.0, 10_000.0);
    assert!((3350..=3500).contains(&regular), "{regular}");
    assert!((6350..=6500).contains(&golden), "{golden}");
    assert!(all >= 9900, "{all}");
    // Å synge den frie noten alene gir ingenting.
    assert_eq!(sing_only(&song, 5000.0, 8000.0), 0);
}

#[test]
fn line_bonus_is_full_at_90_percent_but_not_below() {
    // To like linjer. Den ene synges hele, den andre i 90 % av lengden: begge gir full linjebonus.
    let song = inline_song(": 0 40 0 a\n- 40\n: 40 40 0 b\n");
    let lenient = |sing_ms: f64| {
        let mut frames = perfect().frames(&song, 0, "p1");
        for f in &mut frames {
            // linje 2 går fra 5000 til 10000 ms
            if f.t >= 5000.0 + sing_ms {
                f.midi = None;
                f.rms = 0.0;
                f.clarity = 0.0;
            }
        }
        let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
        final_score(&run(&mut s, frames), "p1")
    };
    let full = lenient(5000.0);
    let ninety = lenient(4500.0);
    let half = lenient(2500.0);
    // 90 %: notepoengene synker med ca. 450 (halve linjen × 10 %), men linjebonusen er intakt.
    assert!(
        (full as i32 - ninety as i32 - 450).abs() < 120,
        "{full} {ninety}"
    );
    // 50 %: notepoeng −2250 og linjebonus −500 × (1 − 0,5/0,9).
    let expected_drop = 2250.0 + 500.0 * (1.0 - 0.5 / 0.9);
    assert!(
        ((full - half) as f64 - expected_drop).abs() < 200.0,
        "{full} {half}"
    );
}

#[test]
fn session_rejects_bad_lanes() {
    let song = song("skala-test");
    let new = |lanes: &[Lane]| {
        ScoringSession::new(
            song.clone(),
            lanes,
            Difficulty::Easy,
            GameMode::Duel,
            Titles::builtin(),
        )
        .err()
    };
    assert_eq!(new(&[]), Some(SessionError::NoLanes));
    assert_eq!(
        new(&[lane("a", 0), lane("a", 0)]),
        Some(SessionError::DuplicatePlayer("a".into()))
    );
    assert_eq!(
        new(&[lane("a", 1)]),
        Some(SessionError::NoSuchTrack {
            player: "a".into(),
            track: 1,
            parts: 1
        })
    );
}

#[test]
fn test_songs_are_valid_and_complete() {
    for name in ALL_SONGS {
        let loaded = load_song_dir(songs_dev(name)).unwrap();
        assert_eq!(loaded.meta.id, name);
        assert!(loaded.warnings.is_empty(), "{name}: {:?}", loaded.warnings);
        assert!(loaded.song.total_duration_ms > 5000.0);
        let view = loaded.view();
        assert_eq!(view.tracks.len(), loaded.song.parts.len());
        assert!(view.tracks.iter().all(|t| !t.is_empty()));
    }
    let duett = load_song_dir(songs_dev("duett-test")).unwrap();
    assert!(duett.song.is_duet);
    let blandet = load_song_dir(songs_dev("blandet-test")).unwrap();
    assert!(
        !blandet.song.header.bpm_changes.is_empty(),
        "BPM-skifte mangler"
    );
    let kinds: Vec<_> = blandet
        .song
        .parts
        .iter()
        .flat_map(|p| &p.lines)
        .flat_map(|l| &l.notes)
        .map(|n| n.note_type)
        .collect();
    for k in [
        encore_core::NoteType::Regular,
        encore_core::NoteType::Golden,
        encore_core::NoteType::Freestyle,
        encore_core::NoteType::Rap,
        encore_core::NoteType::RapGolden,
    ] {
        assert!(kinds.contains(&k), "{k:?} mangler i blandet-test");
    }
}

// ---------------------------------------------------------------------------
// Allsang med forsinkelse, pakker og mikrofoner som faller ut
// ---------------------------------------------------------------------------

/// Rammer med ankomsttid (vertsklokke da de kom fram), levert i ankomstrekkefølge.
fn in_arrival_order(mut timed: Vec<(f64, PitchFrame)>) -> Vec<PitchFrame> {
    timed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    timed.into_iter().map(|(_, f)| f).collect()
}

/// Rammer som kommer rett etter at de er laget, med `latency_ms` lagt til `t` (slik `PitchFrame.t` ser ut før fratrekk).
fn on_time(frames: Vec<PitchFrame>, latency_ms: f64) -> Vec<(f64, PitchFrame)> {
    shift_t(frames, latency_ms)
        .into_iter()
        .map(|f| (f.t, f))
        .collect()
}

/// Mobil: `per_packet` rammer i hver pakke, pakka kommer `net_ms` etter siste ramme.
fn in_packets(frames: Vec<PitchFrame>, per_packet: usize, net_ms: f64) -> Vec<(f64, PitchFrame)> {
    let mut out = Vec::new();
    for chunk in frames.chunks(per_packet) {
        let at = chunk.last().unwrap().t + net_ms;
        out.extend(chunk.iter().map(|f| (at, f.clone())));
    }
    out
}

fn silent(frames: Vec<PitchFrame>) -> Vec<PitchFrame> {
    frames
        .into_iter()
        .map(|f| PitchFrame {
            midi: None,
            clarity: 0.0,
            rms: 0.0,
            ..f
        })
        .collect()
}

fn lane_lat(id: &str, latency_ms: f64) -> Lane {
    Lane {
        player: player(id, latency_ms),
        track_index: 0,
    }
}

fn sing_along(song: &Song, lanes: &[Lane]) -> ScoringSession {
    session(song, lanes, Difficulty::Medium, GameMode::SingAlong)
}

fn max_score_event(events: &[HostEvent]) -> u32 {
    events
        .iter()
        .filter_map(|e| match e {
            HostEvent::Score { score, .. } => Some(*score),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn sing_along_with_different_latencies_and_a_silent_mic_scores_the_good_mic() {
    let song = song("skala-test");
    // Gode mikrofon har 120 ms forsinkelse, stille har 30 ms. Rammene kommer i rå ankomstrekkefølge.
    let good = on_time(perfect().frames(&song, 0, "good"), 120.0);
    let quiet = on_time(
        silent(FakeSinger::default().frames(&song, 0, "quiet")),
        30.0,
    );
    let lanes = [lane_lat("good", 120.0), lane_lat("quiet", 30.0)];
    let mut s = sing_along(&song, &lanes);
    let events = run_in_order(&mut s, in_arrival_order([good, quiet].concat()));
    assert!(
        final_score(&events, "good") >= 9500,
        "{}",
        final_score(&events, "good")
    );
}

#[test]
fn sing_along_with_a_wrong_mic_and_different_latencies_is_not_worse_than_the_good_one_alone() {
    let song = song("skala-test");
    let good = on_time(perfect().frames(&song, 0, "good"), 120.0);
    let bad = on_time(
        FakeSinger {
            accuracy: 0.0,
            seed: 9,
            ..Default::default()
        }
        .frames(&song, 0, "bad"),
        30.0,
    );
    let lanes = [lane_lat("good", 120.0), lane_lat("bad", 30.0)];
    let mut s = sing_along(&song, &lanes);
    let events = run_in_order(&mut s, in_arrival_order([good, bad].concat()));
    assert!(
        final_score(&events, "good") >= 9500,
        "{}",
        final_score(&events, "good")
    );
}

#[test]
fn sing_along_with_a_phone_sending_packets_of_five_frames() {
    // 5 rammer per pakke (100 ms) og 30 ms nett, mot en kablet mikrofon som kommer i tide.
    let song = song("skala-test");
    let phone = in_packets(perfect().frames(&song, 0, "phone"), 5, 30.0);
    let wired = on_time(
        FakeSinger {
            accuracy: 0.0,
            seed: 9,
            ..Default::default()
        }
        .frames(&song, 0, "wired"),
        0.0,
    )
    .into_iter()
    .map(|(t, f)| (t + 5.0, f))
    .collect::<Vec<_>>();
    let lanes = [lane_lat("phone", 0.0), lane_lat("wired", 0.0)];
    let mut s = sing_along(&song, &lanes);
    let events = run_in_order(&mut s, in_arrival_order([phone, wired].concat()));
    assert!(
        final_score(&events, "phone") >= 9500,
        "{}",
        final_score(&events, "phone")
    );
}

#[test]
fn sing_along_with_both_mics_delivering_in_100_ms_clumps() {
    let song = song("skala-test");
    let a = in_packets(perfect().frames(&song, 0, "a"), 5, 30.0);
    let b = in_packets(perfect().frames(&song, 0, "b"), 8, 70.0);
    let mut s = sing_along(&song, &[lane("a", 0), lane("b", 0)]);
    let events = run_in_order(&mut s, in_arrival_order([a, b].concat()));
    assert!(
        final_score(&events, "a") >= 9500,
        "{}",
        final_score(&events, "a")
    );
}

#[test]
fn sing_along_keeps_scoring_when_a_mic_drops_out_mid_song() {
    let song = song("skala-test");
    let half = song.total_duration_ms / 2.0;
    let steady = perfect().frames(&song, 0, "steady");
    let dropped: Vec<_> = perfect()
        .frames(&song, 0, "dropped")
        .into_iter()
        .filter(|f| f.t < half)
        .collect();
    let mut s = sing_along(&song, &[lane("steady", 0), lane("dropped", 0)]);
    let events = run_in_order(&mut s, [steady, dropped].concat());
    assert!(
        final_score(&events, "steady") >= 9500,
        "{}",
        final_score(&events, "steady")
    );
}

#[test]
fn sing_along_does_not_wait_for_a_mic_that_never_delivers() {
    let song = song("skala-test");
    let mut s = sing_along(&song, &[lane("steady", 0), lane("never", 0)]);
    let events = run_in_order(&mut s, perfect().frames(&song, 0, "steady"));
    assert!(final_score(&events, "steady") >= 9500);
    // Poengene kommer underveis, ikke først ved slutten.
    let first_score_at = events
        .iter()
        .position(|e| matches!(e, HostEvent::Score { .. }))
        .unwrap();
    assert!(first_score_at < events.len() / 2);
}

#[test]
fn sing_along_survives_a_mic_that_comes_back_with_old_frames() {
    // Mikrofon b henger i 2 sekunder og leverer så alt på en gang: de gamle rammene er for sene og kastes, uten skade.
    let song = song("skala-test");
    let a = on_time(perfect().frames(&song, 0, "a"), 0.0);
    let b: Vec<_> = on_time(perfect().frames(&song, 0, "b"), 0.0)
        .into_iter()
        .map(|(t, f)| {
            (
                if (3000.0..5000.0).contains(&t) {
                    5000.0
                } else {
                    t
                },
                f,
            )
        })
        .collect();
    let mut s = sing_along(&song, &[lane("a", 0), lane("b", 0)]);
    let events = run_in_order(&mut s, in_arrival_order([a, b].concat()));
    assert!(
        final_score(&events, "a") >= 9500,
        "{}",
        final_score(&events, "a")
    );
    assert!(max_score_event(&events) <= 10_000);
}

fn run_in_order(s: &mut ScoringSession, frames: Vec<PitchFrame>) -> Vec<HostEvent> {
    let mut events = Vec::new();
    for f in &frames {
        events.extend(s.process_frame(f));
    }
    events.extend(s.finish());
    events
}

#[test]
fn sing_along_requires_everyone_on_the_same_part() {
    let song = song("duett-test");
    let err = ScoringSession::new(
        song,
        &[lane("p1", 0), lane("p2", 1)],
        Difficulty::Medium,
        GameMode::SingAlong,
        Titles::builtin(),
    )
    .err()
    .unwrap();
    assert_eq!(
        err,
        SessionError::SingAlongTrackMismatch {
            player: "p2".into(),
            track: 1,
            first: "p1".into(),
            first_track: 0
        }
    );
    assert!(
        err.to_string()
            .contains("allsang krever at alle synger samme stemme"),
        "{err}"
    );
    // To spillere på samme stemme i en duettsang er greit.
    let song = self::song("duett-test");
    assert!(ScoringSession::new(
        song,
        &[lane("p1", 1), lane("p2", 1)],
        Difficulty::Medium,
        GameMode::SingAlong,
        Titles::builtin()
    )
    .is_ok());
}

// ---------------------------------------------------------------------------
// Frie noter og grenseverdier
// ---------------------------------------------------------------------------

#[test]
fn free_notes_are_never_drawn_as_hits() {
    // Én fri note (0–2000 ms) og en vanlig (2000–4000 ms). Sangeren synger hele tiden en tone som treffer begge.
    let song = inline_song("F 0 16 0 fri\n- 16\n: 16 16 0 a\n");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Easy, GameMode::Duel);
    let mut events = Vec::new();
    let mut t = 0.0;
    while t < 4000.0 {
        let f = PitchFrame {
            player_id: "p1".into(),
            t,
            midi: Some(60.0),
            clarity: 0.95,
            rms: 0.2,
        };
        events.extend(s.process_frame(&f));
        t += 20.0;
    }
    let mut free_voiced = 0;
    for e in &events {
        if let HostEvent::Pitch {
            song_ms, midi, hit, ..
        } = e
        {
            if (200.0..1800.0).contains(song_ms) {
                assert!(
                    midi.is_some(),
                    "tonekurven skal fortsatt tegnes ved {song_ms}"
                );
                assert!(!hit, "fri note er tegnet som treff ved {song_ms}");
                free_voiced += 1;
            }
            if (2400.0..3800.0).contains(song_ms) {
                assert!(*hit, "vanlig note skal treffe ved {song_ms}");
            }
        }
    }
    assert!(free_voiced > 50);
}

#[test]
fn a_song_with_only_free_notes_scores_zero_without_dividing_by_zero() {
    let song = inline_song("F 0 8 0 a\n- 8\nF 8 8 2 b\n");
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let events = run(&mut s, perfect().frames(&song, 0, "p1"));
    assert_eq!(final_score(&events, "p1"), 0);
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, HostEvent::LineRated { .. })),
        "frie linjer rangeres ikke"
    );
    let mut s = sing_along(&song, &[lane("p1", 0), lane("p2", 0)]);
    let mut frames = perfect().frames(&song, 0, "p1");
    frames.extend(perfect().frames(&song, 0, "p2"));
    assert_eq!(final_score(&run(&mut s, frames), "p1"), 0);
}

#[test]
fn a_song_without_any_notes_can_be_scored() {
    let song =
        parse_ultrastar_txt("#TITLE:T\n#ARTIST:A\n#MP3:a.wav\n#BPM:120\n#GAP:0\nE\n").unwrap();
    let mut s = session(&song, &[lane("p1", 0)], Difficulty::Medium, GameMode::Duel);
    let f = PitchFrame {
        player_id: "p1".into(),
        t: 100.0,
        midi: Some(60.0),
        clarity: 0.9,
        rms: 0.2,
    };
    s.process_frame(&f);
    assert_eq!(final_score(&s.finish(), "p1"), 0);
}

#[test]
fn score_never_exceeds_10000_even_with_duplicated_frames() {
    for name in ALL_SONGS {
        let song = song(name);
        let lanes = [lane("p1", 0)];
        let mut s = session(&song, &lanes, Difficulty::Easy, GameMode::Duel);
        let mut frames = perfect().frames(&song, 0, "p1");
        frames.extend(frames.clone());
        frames.extend(frames.clone());
        let events = run(&mut s, frames);
        assert!(max_score_event(&events) <= 10_000, "{name}");
        assert!(final_score(&events, "p1") <= 10_000, "{name}");
        // Og i allsang med mange mikrofoner som alle synger perfekt.
        let lanes: Vec<_> = (0..4).map(|i| lane(&format!("m{i}"), 0)).collect();
        let mut s = sing_along(&song, &lanes);
        let frames: Vec<_> = (0..4)
            .flat_map(|i| perfect().frames(&song, 0, &format!("m{i}")))
            .collect();
        let events = run(&mut s, frames);
        assert!(max_score_event(&events) <= 10_000, "{name} allsang");
    }
}
