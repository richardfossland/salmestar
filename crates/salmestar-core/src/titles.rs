//! Titler etter poeng, fra `content/titles.nb.json`. Humortekst ligger i JSON, aldri i koden.

use serde::Deserialize;

const BUILTIN: &str = include_str!("../../../content/titles.nb.json");

#[derive(Debug, thiserror::Error)]
pub enum TitlesError {
    #[error("kunne ikke lese titler: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("titlene er ugyldige: {0}")]
    Invalid(String),
}

#[derive(Debug, Deserialize)]
struct File {
    titles: Vec<Entry>,
}

#[derive(Debug, Clone, Deserialize)]
struct Entry {
    min: u32,
    title: String,
}

/// Titteltabell, sortert stigende på `min`.
#[derive(Debug, Clone)]
pub struct Titles {
    entries: Vec<Entry>,
}

impl Titles {
    /// Tabellen som ligger i `content/titles.nb.json` (kompilert inn).
    pub fn builtin() -> Self {
        Self::from_json(BUILTIN).expect("content/titles.nb.json er ugyldig")
    }

    pub fn from_json(json: &str) -> Result<Self, TitlesError> {
        let file: File = serde_json::from_str(json)?;
        let mut entries = file.titles;
        entries.sort_by_key(|e| e.min);
        if entries.first().map(|e| e.min) != Some(0) {
            return Err(TitlesError::Invalid(
                "den laveste tittelen må gjelde fra 0 poeng".into(),
            ));
        }
        if let Some(e) = entries.iter().find(|e| e.title.trim().is_empty()) {
            return Err(TitlesError::Invalid(format!(
                "tom tittel ved {} poeng",
                e.min
            )));
        }
        Ok(Self { entries })
    }

    /// Tittelen med høyest `min` som er ≤ poengsummen (`min` er inkludert).
    pub fn title_for(&self, score: u32) -> &str {
        self.entries
            .iter()
            .rev()
            .find(|e| e.min <= score)
            .map(|e| e.title.as_str())
            .unwrap_or_else(|| self.entries[0].title.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_matches_the_plan_table() {
        let t = Titles::builtin();
        assert_eq!(t.title_for(0), "Kirkerotte");
        assert_eq!(t.title_for(1999), "Kirkerotte");
        assert_eq!(t.title_for(2000), "Kaffekoker på kirkekaffen");
        assert_eq!(t.title_for(5499), "Klokker");
        assert_eq!(t.title_for(5500), "Korist");
        assert_eq!(t.title_for(8999), "Kantor");
        assert_eq!(t.title_for(9000), "Hillsong-legende");
        assert_eq!(t.title_for(9599), "Hillsong-legende");
        assert_eq!(t.title_for(9600), "Erkeengel");
        assert_eq!(t.title_for(10_000), "Erkeengel");
    }

    #[test]
    fn unsorted_input_is_sorted() {
        let t = Titles::from_json(r#"{"titles":[{"min":100,"title":"B"},{"min":0,"title":"A"}]}"#)
            .unwrap();
        assert_eq!(t.title_for(50), "A");
        assert_eq!(t.title_for(100), "B");
    }

    #[test]
    fn table_must_start_at_zero() {
        assert!(Titles::from_json(r#"{"titles":[{"min":10,"title":"A"}]}"#).is_err());
        assert!(Titles::from_json(r#"{"titles":[]}"#).is_err());
        assert!(Titles::from_json("ikke json").is_err());
    }
}
