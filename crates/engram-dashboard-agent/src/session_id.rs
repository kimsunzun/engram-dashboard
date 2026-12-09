//! `SessionId` — a harness's conversation id as an opaque, bounded string.
//!
//! ACP session ids are opaque strings (the spec fixes no shape), so the bound and the character rule are the only checks: 1–256
//!   bytes, no control characters. A UUID serializes as the same JSON string, so a stored UUID reads back as a `SessionId`.
//! The id is peer text: its `Debug` prints the length only, and there is no `Display`.
// ADR-0475

use std::fmt;

use serde::{Deserialize, Serialize};

/// The most bytes a session id may hold.
pub const MAX_SESSION_ID_BYTES: usize = 256;
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

/// Why a string is not a usable session id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnusableSessionId {
    Empty,
    TooLong { bytes: usize },
    ControlCharacter,
}

impl fmt::Display for UnusableSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the agent gave an unusable session id (empty)"),
            Self::TooLong { bytes } => write!(
                f,
                "the agent gave an unusable session id ({bytes} bytes, at most {MAX_SESSION_ID_BYTES})"
            ),
            Self::ControlCharacter => write!(
                f,
                "the agent gave an unusable session id (control character)"
            ),
        }
    }
}

impl std::error::Error for UnusableSessionId {}

impl SessionId {
    pub fn parse(id: impl Into<String>) -> Result<Self, UnusableSessionId> {
        let id = id.into();
        if id.is_empty() {
            return Err(UnusableSessionId::Empty);
        }
        if id.len() > MAX_SESSION_ID_BYTES {
            return Err(UnusableSessionId::TooLong { bytes: id.len() });
        }
        if id.chars().any(char::is_control) {
            return Err(UnusableSessionId::ControlCharacter);
        }
        Ok(Self(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The nil reading of the UUID-only paths: any spelling `Uuid::parse_str` reads as nil counts, as it did while the id was
    ///   a `Uuid` — a stored nil reads as no session there (ADR-0218): the held-file capture launches fresh on it and a harness
    ///   resuming by the stored id refuses it. ★Never asked for an ACP launch★: an adapter's id is opaque, and any usable one,
    ///   a nil spelling included, is a real session.
    // ADR-0475 decision 9
    pub fn is_nil_uuid(&self) -> bool {
        self.as_uuid().is_some_and(|id| id.is_nil())
    }

    /// The id as a UUID, for a path that names its session only by one — `None` when it is not one. Every spelling
    ///   `Uuid::parse_str` reads is accepted, so a hand-edited spelling comes back as the canonical form.
    pub fn as_uuid(&self) -> Option<uuid::Uuid> {
        uuid::Uuid::parse_str(&self.0).ok()
    }
}

/// A drawn UUID is always a usable id — the terminal paths that issue the id draw one (ADR-0475 decision 9).
impl From<uuid::Uuid> for SessionId {
    fn from(id: uuid::Uuid) -> Self {
        Self(id.to_string())
    }
}

impl TryFrom<String> for SessionId {
    type Error = UnusableSessionId;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        Self::parse(id)
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> Self {
        id.0
    }
}

/// The id prints as its length.
impl fmt::Debug for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SessionId(len={})", self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opaque_id_within_the_bound_is_kept_as_written() {
        let id = SessionId::parse("sess_01J9 opaque/id:with=punctuation").unwrap();
        assert_eq!(id.as_str(), "sess_01J9 opaque/id:with=punctuation");
    }

    #[test]
    fn the_bound_is_256_bytes_counted_in_bytes() {
        assert!(SessionId::parse("a".repeat(MAX_SESSION_ID_BYTES)).is_ok());
        assert_eq!(
            SessionId::parse("a".repeat(MAX_SESSION_ID_BYTES + 1)),
            Err(UnusableSessionId::TooLong { bytes: 257 })
        );
        // 86 three-byte characters = 258 bytes, though only 86 characters.
        let wide = '\u{AC00}'.to_string().repeat(86);
        assert_eq!(
            SessionId::parse(wide),
            Err(UnusableSessionId::TooLong { bytes: 258 })
        );
    }

    #[test]
    fn an_empty_id_is_unusable() {
        assert_eq!(SessionId::parse(""), Err(UnusableSessionId::Empty));
    }

    #[test]
    fn a_control_character_makes_an_id_unusable() {
        for control in ['\n', '\t', '\u{0}', '\u{7f}', '\u{85}'] {
            let id = format!("a{control}b");
            assert_eq!(
                SessionId::parse(id),
                Err(UnusableSessionId::ControlCharacter),
                "{control:?}"
            );
        }
    }

    #[test]
    fn a_stored_uuid_reads_back_and_writes_the_same_json_string() {
        let uuid = uuid::Uuid::new_v4();
        let stored = serde_json::to_string(&uuid).unwrap();
        let id: SessionId = serde_json::from_str(&stored).unwrap();
        assert_eq!(id.as_str(), uuid.to_string());
        assert_eq!(serde_json::to_string(&id).unwrap(), stored);
    }

    #[test]
    fn reading_an_unusable_id_fails() {
        let escaped_control = format!("\"a{}u0001b\"", '\\');
        assert!(serde_json::from_str::<SessionId>("\"\"").is_err());
        assert!(serde_json::from_str::<SessionId>(&escaped_control).is_err());
        assert!(serde_json::from_str::<SessionId>("7").is_err());
    }

    #[test]
    fn every_uuid_spelling_of_nil_reads_as_nil() {
        assert!(SessionId::from(uuid::Uuid::nil()).is_nil_uuid());
        for nil in [
            "00000000000000000000000000000000",
            "{00000000-0000-0000-0000-000000000000}",
            "urn:uuid:00000000-0000-0000-0000-000000000000",
        ] {
            assert!(SessionId::parse(nil).unwrap().is_nil_uuid(), "{nil}");
        }
        for other in ["sess-0", "0"] {
            assert!(!SessionId::parse(other).unwrap().is_nil_uuid(), "{other}");
        }
    }

    #[test]
    fn a_uuid_spelling_reads_back_as_the_canonical_uuid() {
        let uuid = uuid::Uuid::new_v4();
        let braced_upper = format!("{{{}}}", uuid.to_string().to_uppercase());
        assert_eq!(
            SessionId::parse(braced_upper).unwrap().as_uuid(),
            Some(uuid)
        );
        assert_eq!(SessionId::parse("sess & calc").unwrap().as_uuid(), None);
    }

    #[test]
    fn debug_prints_only_the_length() {
        let id = SessionId::parse("MRK7peer-session").unwrap();
        assert_eq!(format!("{id:?}"), "SessionId(len=16)");
    }

    #[test]
    fn the_error_text_names_the_start_failure() {
        assert!(UnusableSessionId::Empty
            .to_string()
            .starts_with("the agent gave an unusable session id"));
    }
}
