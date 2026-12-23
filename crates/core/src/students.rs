//! The coach's students (plan 10.2): who they are in replays, and notes about them. A file of its own beside the
//! settings, so that notes don't share a file with anything that gets reset. Pure: the app reads and writes the file.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The schema this build writes.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Student {
    pub id: Uuid,
    pub name: String,
    /// How they are found in replays: connect codes (`ABC#123`), or names or tags where there is no code.
    #[serde(default)]
    pub players: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

/// What separates several players in the browser's player filter.
pub const OR: char = '|';

impl Student {
    pub fn new(name: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.trim().to_string(),
            players: Vec::new(),
            notes: String::new(),
        }
    }

    /// Add a connect code or name. `false` if it's empty or there already.
    pub fn add_player(&mut self, player: &str) -> bool {
        let new: Vec<String> = player
            .split(OR)
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty() && !self.players.iter().any(|q| q.to_lowercase() == p.to_lowercase()))
            .collect();
        let some = !new.is_empty();
        self.players.extend(new);
        some
    }

    /// The browser's player filter that finds their games (empty: none are known).
    pub fn filter(&self) -> String {
        self.players.join(&format!(" {OR} "))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Students {
    pub schema_version: u32,
    #[serde(default)]
    pub students: Vec<Student>,
}

impl Default for Students {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            students: Vec::new(),
        }
    }
}

/// Why a file can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StudentsError {
    Invalid(String),
    /// Written by a newer version of the app: must not be overwritten.
    TooNew(u32),
}

impl Students {
    pub fn from_json(text: &[u8]) -> Result<Self, StudentsError> {
        // The version first: a newer file may be shaped otherwise.
        #[derive(Deserialize)]
        struct Version {
            schema_version: u32,
        }
        let invalid = |e: serde_json::Error| StudentsError::Invalid(e.to_string());
        let v: Version = serde_json::from_slice(text).map_err(invalid)?;
        if v.schema_version > SCHEMA_VERSION {
            return Err(StudentsError::TooNew(v.schema_version));
        }
        serde_json::from_slice(text).map_err(invalid)
    }

    pub fn get(&self, id: Uuid) -> Option<&Student> {
        self.students.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: Uuid) -> Option<&mut Student> {
        self.students.iter_mut().find(|s| s.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_are_kept_once_and_make_a_filter() {
        let mut s = Student::new(" Sam ");
        assert_eq!((s.name.as_str(), s.filter().as_str()), ("Sam", ""));
        assert!(s.add_player(" SAM#123 "));
        assert!(!s.add_player("sam#123"));
        assert!(!s.add_player("  "));
        assert!(s.add_player("SAM#123 | alt#9"));
        assert_eq!(s.players, ["SAM#123", "alt#9"]);
        assert_eq!(s.filter(), "SAM#123 | alt#9");
    }

    #[test]
    fn files_are_read_back_and_newer_ones_refused() {
        let mut f = Students::default();
        f.students.push(Student::new("Sam"));
        let json = serde_json::to_vec(&f).unwrap();
        assert_eq!(Students::from_json(&json).unwrap(), f);
        let few = format!(
            r#"{{"schema_version":1,"students":[{{"id":"{}","name":"x"}}]}}"#,
            f.students[0].id
        );
        assert_eq!(Students::from_json(few.as_bytes()).unwrap().students[0].notes, "");
        let newer = br#"{"schema_version":2,"students":"something else"}"#;
        assert_eq!(Students::from_json(newer), Err(StudentsError::TooNew(2)));
        assert!(matches!(
            Students::from_json(b"{}"),
            Err(StudentsError::Invalid(_))
        ));
    }
}
