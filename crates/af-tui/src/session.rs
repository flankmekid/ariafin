//! The queue, playback position, shuffle and repeat, saved between runs.

use std::path::PathBuf;

use af_core::types::{RepeatMode, TrackId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Server the track IDs belong to.
    pub server_name:   String,
    /// Queue tracks in the order the queue was built.
    pub track_ids:     Vec<TrackId>,
    /// Play order, as indices into `track_ids`.
    pub order:         Vec<usize>,
    /// Current position in `order`.
    pub pos:           Option<usize>,
    pub position_secs: f64,
    pub shuffle:       bool,
    pub repeat:        RepeatMode,
}

fn session_path() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("ariafin").join("session.json"))
}

impl Session {
    pub fn load() -> Option<Self> {
        let raw = std::fs::read_to_string(session_path()?).ok()?;
        match serde_json::from_str::<Self>(&raw) {
            Ok(s) if s.is_valid() => Some(s),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("ignoring unreadable session file: {e}");
                None
            }
        }
    }

    pub fn save(&self) {
        let Some(path) = session_path() else { return };
        let result = (|| -> anyhow::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Write then rename so a crash never leaves a half-written file.
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec(self)?)?;
            std::fs::rename(tmp, &path)?;
            Ok(())
        })();
        if let Err(e) = result {
            tracing::warn!("failed to save session: {e}");
        }
    }

    /// `order` is a permutation of `track_ids` and `pos` points into it.
    pub fn is_valid(&self) -> bool {
        let n = self.track_ids.len();
        let mut seen = vec![false; n];
        self.order.len() == n
            && self.order.iter().all(|&i| i < n && !std::mem::replace(&mut seen[i], true))
            && self.pos.is_none_or(|p| p < n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session {
            server_name:   "home".into(),
            track_ids:     vec![TrackId("a".into()), TrackId("b".into()), TrackId("c".into())],
            order:         vec![2, 0, 1],
            pos:           Some(1),
            position_secs: 42.5,
            shuffle:       true,
            repeat:        RepeatMode::All,
        }
    }

    #[test]
    fn roundtrips_through_json() {
        let s = session();
        let raw = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Session>(&raw).unwrap(), s);
    }

    #[test]
    fn rejects_inconsistent_order() {
        assert!(session().is_valid());
        assert!(!Session { order: vec![0, 0, 1], ..session() }.is_valid());
        assert!(!Session { order: vec![0, 1], ..session() }.is_valid());
        assert!(!Session { pos: Some(3), ..session() }.is_valid());
    }
}
