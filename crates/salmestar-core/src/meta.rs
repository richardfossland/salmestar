//! `salmestar.json`: SalmeStar-data ved siden av UltraStar-fila. Rettighetsfeltene er påkrevd.

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum MetaError {
    #[error("salmestar.json kunne ikke leses: {0}")]
    Parse(#[from] serde_json::Error),
    /// Én norsk melding per feil.
    #[error("salmestar.json er ugyldig: {}", .0.join("; "))]
    Invalid(Vec<String>),
}

/// `free` eller `licensed`. Alt annet avvises ved lesing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum License {
    Free,
    Licensed,
}

/// Rettigheter. Alle feltene er påkrevd, både i JSON og som ikke-tom tekst.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rights {
    pub text: String,
    pub melody: String,
    pub recording: String,
    pub license: License,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SalmeStarMeta {
    pub id: String,
    pub category: String,
    pub theme: String,
    /// 1 (enkel) til 3 (vanskelig). Valgfri.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<u8>,
    pub rights: Rights,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl SalmeStarMeta {
    /// Leser og validerer.
    pub fn from_json(json: &str) -> Result<Self, MetaError> {
        let meta: Self = serde_json::from_str(json)?;
        meta.validate()?;
        Ok(meta)
    }

    pub fn validate(&self) -> Result<(), MetaError> {
        let mut errors = Vec::new();
        let valid_id = !self.id.is_empty()
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid_id {
            errors.push(format!(
                "id «{}» må bestå av små bokstaver (a–z), tall og bindestrek",
                self.id
            ));
        }
        for (name, value) in [
            ("category", &self.category),
            ("theme", &self.theme),
            ("rights.text", &self.rights.text),
            ("rights.melody", &self.rights.melody),
            ("rights.recording", &self.rights.recording),
        ] {
            if value.trim().is_empty() {
                errors.push(format!("feltet {name} kan ikke være tomt"));
            }
        }
        if let Some(d) = self.difficulty {
            if !(1..=3).contains(&d) {
                errors.push(format!("difficulty må være 1–3, ikke {d}"));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(MetaError::Invalid(errors))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = r#"{
      "id": "deilig-er-jorden",
      "category": "salme",
      "theme": "vinter-stjernehimmel",
      "difficulty": 2,
      "rights": {
        "text": "Fri (B.S. Ingemann, d. 1862)",
        "melody": "Fri (schlesisk folketone)",
        "recording": "Egen innspilling, Richard 2026",
        "license": "free"
      },
      "tags": ["jul", "kjent"]
    }"#;

    #[test]
    fn plan_example_is_valid() {
        let m = SalmeStarMeta::from_json(OK).unwrap();
        assert_eq!(m.rights.license, License::Free);
        assert_eq!(m.tags, vec!["jul", "kjent"]);
        assert_eq!(m.difficulty, Some(2));
    }

    #[test]
    fn licensed_is_accepted() {
        let json = OK.replace(r#""license": "free""#, r#""license": "licensed""#);
        assert_eq!(
            SalmeStarMeta::from_json(&json).unwrap().rights.license,
            License::Licensed
        );
    }

    #[test]
    fn unknown_license_is_rejected() {
        let json = OK.replace(r#""license": "free""#, r#""license": "kanskje""#);
        assert!(matches!(
            SalmeStarMeta::from_json(&json),
            Err(MetaError::Parse(_))
        ));
    }

    #[test]
    fn rights_are_required() {
        let mut v: serde_json::Value = serde_json::from_str(OK).unwrap();
        v.as_object_mut().unwrap().remove("rights");
        assert!(matches!(
            SalmeStarMeta::from_json(&v.to_string()),
            Err(MetaError::Parse(_))
        ));
        for field in ["text", "melody", "recording", "license"] {
            let mut v: serde_json::Value = serde_json::from_str(OK).unwrap();
            v["rights"].as_object_mut().unwrap().remove(field);
            assert!(
                matches!(
                    SalmeStarMeta::from_json(&v.to_string()),
                    Err(MetaError::Parse(_))
                ),
                "rights.{field} skal være påkrevd"
            );
        }
    }

    #[test]
    fn empty_rights_text_is_rejected_with_norwegian_message() {
        let json = OK.replace("Fri (B.S. Ingemann, d. 1862)", "  ");
        let err = SalmeStarMeta::from_json(&json).unwrap_err();
        assert!(
            err.to_string().contains("rights.text kan ikke være tomt"),
            "{err}"
        );
    }

    #[test]
    fn bad_id_and_difficulty_are_both_reported() {
        let json = OK
            .replace("deilig-er-jorden", "Deilig Er Jorden")
            .replace(r#""difficulty": 2"#, r#""difficulty": 7"#);
        match SalmeStarMeta::from_json(&json).unwrap_err() {
            MetaError::Invalid(errors) => assert_eq!(errors.len(), 2),
            other => panic!("uventet: {other}"),
        }
    }
}
