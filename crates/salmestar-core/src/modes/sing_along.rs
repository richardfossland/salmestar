//! Allsang: ingen taper. Alles treff fyller én felles «menighetsmåler» 0–100.
//!
//! Kalleren (poengøkta eller verten) sier for hvert tidspunkt med en sunget tone hvor mange
//! mikrofoner som er med (`singers`) og hvor mange som treffer nå (`hits`). Måleren jevner
//! ut verdien (stiger raskere enn den faller), og gir [`MeterEvent`] når den krysser en
//! terskel, slik at skjermen kan reagere. Mikrofon som faller ut slutter bare å telle med i
//! `singers`. Tekster til nivåene hører hjemme i `content/*.json`.

use serde::{Deserialize, Serialize};

/// Tidskonstant (ms) når måleren stiger mot målet.
pub const RISE_TAU_MS: f64 = 800.0;
/// Tidskonstant (ms) når måleren faller. Tregere, så den ikke flimrer.
pub const FALL_TAU_MS: f64 = 1500.0;
/// Størst tidssteg som regnes mellom to observasjoner (ms). Pauser mellom linjer hopper ikke måleren.
pub const MAX_STEP_MS: f64 = 250.0;
/// Steg brukt ved første observasjon (ms).
pub const FIRST_STEP_MS: f64 = 50.0;
/// Måleren må falle så mange poeng under en terskel før nivået går ned (hindrer flimring).
pub const HYSTERESIS: f64 = 3.0;

/// Nivåer med terskler ved 20, 40, 60 og 80.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeterLevel {
    Silent,
    Warming,
    Singing,
    Roaring,
    Hallelujah,
}

impl MeterLevel {
    pub const ALL: [MeterLevel; 5] = [
        MeterLevel::Silent,
        MeterLevel::Warming,
        MeterLevel::Singing,
        MeterLevel::Roaring,
        MeterLevel::Hallelujah,
    ];

    /// Laveste måleverdi som gir dette nivået.
    pub fn threshold(self) -> f64 {
        match self {
            MeterLevel::Silent => 0.0,
            MeterLevel::Warming => 20.0,
            MeterLevel::Singing => 40.0,
            MeterLevel::Roaring => 60.0,
            MeterLevel::Hallelujah => 80.0,
        }
    }

    pub fn from_value(v: f64) -> MeterLevel {
        Self::ALL
            .iter()
            .rev()
            .copied()
            .find(|l| v >= l.threshold())
            .unwrap_or(MeterLevel::Silent)
    }

    fn next(self) -> Option<MeterLevel> {
        Self::ALL.get(self as usize + 1).copied()
    }
    fn prev(self) -> Option<MeterLevel> {
        (self as usize).checked_sub(1).map(|i| Self::ALL[i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MeterEvent {
    LevelUp { level: MeterLevel },
    LevelDown { level: MeterLevel },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingAlongSummary {
    /// Snitt av måleren over tiden det ble sunget, 0–100.
    pub average: f64,
    pub peak: f64,
    pub final_value: f64,
    /// Nivået for snittet: kveldens felles «tittel».
    pub level: MeterLevel,
    pub max_singers: u32,
}

#[derive(Debug, Clone)]
pub struct SingAlongMeter {
    value: f64,
    level: MeterLevel,
    last_t: Option<f64>,
    weighted_sum: f64,
    observed_ms: f64,
    peak: f64,
    max_singers: u32,
}

impl Default for SingAlongMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl SingAlongMeter {
    pub fn new() -> Self {
        Self {
            value: 0.0,
            level: MeterLevel::Silent,
            last_t: None,
            weighted_sum: 0.0,
            observed_ms: 0.0,
            peak: 0.0,
            max_singers: 0,
        }
    }

    pub fn value(&self) -> f64 {
        self.value
    }
    pub fn level(&self) -> MeterLevel {
        self.level
    }

    /// Én observasjon på sangtid `t_ms`. `singers` er antall mikrofoner som er med i runden nå
    /// (tilkoblet og ikke falt ut), også de som er stille. `hits` er hvor mange av dem som treffer
    /// og begrenses til `singers`. Er `singers == 0` (ingen mikrofoner, eller instrumental del der
    /// kalleren melder 0) er målet 0, og måleren synker rolig. Kall også under instrumentale
    /// partier (f.eks. hvert 100 ms) så måleren ikke fryser.
    pub fn observe(&mut self, t_ms: f64, singers: u32, hits: u32) -> Vec<MeterEvent> {
        let mut events = Vec::new();
        if !t_ms.is_finite() {
            return events;
        }
        let dt = match self.last_t {
            None => FIRST_STEP_MS,
            Some(prev) => (t_ms - prev).clamp(0.0, MAX_STEP_MS),
        };
        self.last_t = Some(t_ms);
        self.max_singers = self.max_singers.max(singers);

        let target = if singers == 0 {
            0.0
        } else {
            100.0 * f64::from(hits.min(singers)) / f64::from(singers)
        };
        let tau = if target >= self.value {
            RISE_TAU_MS
        } else {
            FALL_TAU_MS
        };
        let alpha = 1.0 - (-dt / tau).exp();
        self.value = (self.value + (target - self.value) * alpha).clamp(0.0, 100.0);
        self.weighted_sum += self.value * dt;
        self.observed_ms += dt;
        self.peak = self.peak.max(self.value);

        while let Some(up) = self.level.next().filter(|l| self.value >= l.threshold()) {
            self.level = up;
            events.push(MeterEvent::LevelUp { level: up });
        }
        while self.value < self.level.threshold() - HYSTERESIS {
            let Some(down) = self.level.prev() else { break };
            self.level = down;
            events.push(MeterEvent::LevelDown { level: down });
        }
        events
    }

    pub fn summary(&self) -> SingAlongSummary {
        let average = if self.observed_ms > 0.0 {
            self.weighted_sum / self.observed_ms
        } else {
            0.0
        };
        SingAlongSummary {
            average,
            peak: self.peak,
            final_value: self.value,
            level: MeterLevel::from_value(average),
            max_singers: self.max_singers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(
        m: &mut SingAlongMeter,
        from_ms: f64,
        secs: f64,
        singers: u32,
        hits: u32,
    ) -> Vec<MeterEvent> {
        let mut ev = vec![];
        let steps = (secs * 20.0) as u32;
        for i in 0..steps {
            ev.extend(m.observe(from_ms + f64::from(i) * 50.0, singers, hits));
        }
        ev
    }

    #[test]
    fn levels_match_thresholds() {
        assert_eq!(MeterLevel::from_value(0.0), MeterLevel::Silent);
        assert_eq!(MeterLevel::from_value(19.9), MeterLevel::Silent);
        assert_eq!(MeterLevel::from_value(20.0), MeterLevel::Warming);
        assert_eq!(MeterLevel::from_value(79.9), MeterLevel::Roaring);
        assert_eq!(MeterLevel::from_value(100.0), MeterLevel::Hallelujah);
    }

    #[test]
    fn everyone_hitting_fills_the_meter_and_fires_each_level_once() {
        let mut m = SingAlongMeter::new();
        let ev = run(&mut m, 0.0, 12.0, 8, 8);
        assert!(m.value() > 95.0);
        assert_eq!(m.level(), MeterLevel::Hallelujah);
        let ups: Vec<MeterLevel> = ev
            .iter()
            .filter_map(|e| match e {
                MeterEvent::LevelUp { level } => Some(*level),
                _ => None,
            })
            .collect();
        assert_eq!(
            ups,
            vec![
                MeterLevel::Warming,
                MeterLevel::Singing,
                MeterLevel::Roaring,
                MeterLevel::Hallelujah
            ]
        );
    }

    #[test]
    fn partial_participation_settles_in_between() {
        let mut m = SingAlongMeter::new();
        run(&mut m, 0.0, 20.0, 10, 5);
        assert!((m.value() - 50.0).abs() < 1.0, "value {}", m.value());
        assert_eq!(m.level(), MeterLevel::Singing);
    }

    #[test]
    fn falls_slower_than_it_rises_and_uses_hysteresis() {
        let mut m = SingAlongMeter::new();
        run(&mut m, 0.0, 10.0, 4, 4);
        let top = m.value();
        let ev = run(&mut m, 10_000.0, 1.0, 4, 0);
        assert!(m.value() < top && m.value() > top * 0.4, "fall is gradual");
        assert!(ev.iter().all(|e| matches!(e, MeterEvent::LevelDown { .. })));
        // Hysterese: verdi like under en terskel gir ikke nedgang.
        let mut h = SingAlongMeter::new();
        h.value = 61.0;
        h.level = MeterLevel::Roaring;
        assert!(h.observe(0.0, 100, 59).is_empty());
        assert_eq!(h.level(), MeterLevel::Roaring);
    }

    #[test]
    fn dropped_mic_only_changes_singer_count() {
        let mut m = SingAlongMeter::new();
        run(&mut m, 0.0, 10.0, 4, 3); // 75 %
                                      // En faller ut: 3 synger, alle treffer.
        run(&mut m, 10_000.0, 10.0, 3, 3);
        assert!(m.value() > 95.0);
        assert_eq!(m.summary().max_singers, 4);
    }

    #[test]
    fn no_singers_or_bad_time_is_ignored_and_hits_are_capped() {
        let mut m = SingAlongMeter::new();
        assert!(m.observe(0.0, 0, 0).is_empty());
        m.observe(f64::NAN, 3, 3);
        assert_eq!(m.summary().average, 0.0);
        run(&mut m, 0.0, 30.0, 2, 99);
        assert!(m.value() <= 100.0);
    }

    #[test]
    fn meter_sinks_calmly_when_nobody_sings() {
        let mut m = SingAlongMeter::new();
        run(&mut m, 0.0, 10.0, 4, 4);
        let top = m.value();
        let ev = run(&mut m, 10_000.0, 1.0, 0, 0);
        assert!(m.value() < top && m.value() > top * 0.4, "synker gradvis");
        assert!(ev.iter().all(|e| matches!(e, MeterEvent::LevelDown { .. })));
        run(&mut m, 11_000.0, 20.0, 0, 0);
        assert!(m.value() < 1.0);
        assert_eq!(m.summary().max_singers, 4);
    }

    #[test]
    fn big_time_jump_does_not_snap_the_meter() {
        let mut m = SingAlongMeter::new();
        m.observe(0.0, 4, 4);
        m.observe(60_000.0, 4, 4); // lang pause før neste linje
        assert!(
            m.value() < 40.0,
            "hoppet er begrenset til ett steg, ikke 60 s"
        );
    }

    #[test]
    fn summary_has_no_loser_just_average_and_peak() {
        let mut m = SingAlongMeter::new();
        assert_eq!(m.summary().level, MeterLevel::Silent);
        run(&mut m, 0.0, 15.0, 6, 6);
        run(&mut m, 15_000.0, 15.0, 6, 0);
        let s = m.summary();
        assert!(s.peak > s.final_value);
        assert!(s.average > 0.0 && s.average < s.peak);
    }
}
