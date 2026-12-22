//! A missing result means that the query failed. Never turn that into
//! an empty list or zero Insights, even while a retry is in flight.
use super::{Entry, History, Profile, Result, Summary};
use crate::config::Desktop;

pub(super) struct Activity {
    revision: u64,
    last_result: u64,
    pub summary: Option<Summary>,
    pub rows: Option<Vec<Entry>>,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            revision: 0,
            last_result: 0,
            summary: Some(Summary::default()),
            rows: Some(Vec::new()),
        }
    }
}

pub(super) struct Snapshot {
    summary: Result<Summary>,
    rows: Result<Vec<Entry>>,
}

impl Activity {
    pub fn begin(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }
    pub fn current(&self, revision: u64) -> bool {
        revision == self.revision
    }
    pub fn saved_transcript(&self, id: &str) -> Option<&str> {
        if !self.current(self.last_result) {
            return None;
        }
        self.rows
            .as_ref()?
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.final_transcript.as_str())
    }
    pub fn can_delete_all(&self) -> bool {
        self.current(self.last_result) && self.rows.as_ref().is_some_and(|rows| !rows.is_empty())
    }
    pub fn read(p: &Profile, opts: &Desktop, query: &str, limit: u32) -> Result<Snapshot> {
        let db = History::open(p)?;
        db.prune(opts)?;
        Ok(Snapshot {
            summary: db.summary(),
            rows: db.search(query, limit),
        })
    }
    pub fn apply(&mut self, revision: u64, result: Result<Snapshot>) {
        if !self.current(revision) {
            return;
        }
        self.last_result = revision;
        (self.summary, self.rows) = match result {
            Ok(snapshot) => (snapshot.summary.ok(), snapshot.rows.ok()),
            Err(_) => (None, None),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_uses_the_full_current_entry_and_preserves_layout() {
        let mut state = Activity::default();
        let full = "One\nTwo\n  Three\nFour";
        let revision = state.begin();
        state.apply(
            revision,
            Ok(Snapshot {
                summary: Ok(Summary::default()),
                rows: Ok(vec![Entry {
                    id: "saved".into(),
                    final_transcript: full.into(),
                    ..Default::default()
                }]),
            }),
        );
        assert_eq!(state.saved_transcript("saved"), Some(full));
        assert_eq!(state.saved_transcript("missing"), None);
        state.begin();
        assert_eq!(state.saved_transcript("saved"), None);
    }

    #[test]
    fn stale_rows_never_authorize_clear_during_a_new_search() {
        let mut state = Activity::default();
        assert!(!state.can_delete_all());
        let loaded = state.begin();
        state.apply(
            loaded,
            Ok(Snapshot {
                summary: Ok(Summary::default()),
                rows: Ok(vec![Entry::default()]),
            }),
        );
        assert!(state.can_delete_all());
        let pending = state.begin();
        assert!(!state.can_delete_all());
        state.apply(
            pending,
            Ok(Snapshot {
                summary: Ok(Summary::default()),
                rows: Ok(vec![]),
            }),
        );
        assert!(!state.can_delete_all());
    }
    #[test]
    fn a_failed_read_stays_visible_until_the_latest_request_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile::open(Some(dir.path().to_owned())).unwrap();
        let db = profile.data.join("history.sqlite3");
        crate::profile::write_private(&db, b"broken database").unwrap();
        let mut state = Activity::default();
        let older = state.begin();
        let current = state.begin();
        let read = || Activity::read(&profile, &Desktop::default(), "", 50);
        state.apply(current, read());
        assert!(state.summary.is_none() && state.rows.is_none());
        assert!(!state.can_delete_all());
        assert_eq!(std::fs::read(&db).unwrap(), b"broken database");
        std::fs::rename(&db, dir.path().join("broken.sqlite3")).unwrap();
        state.apply(older, read());
        assert!(state.summary.is_none() && state.rows.is_none());
        let retry = state.begin();
        assert!(state.summary.is_none() && state.rows.is_none());
        state.apply(retry, read());
        state.apply(current, Err(anyhow::anyhow!("stale failure")));
        assert!(state.summary.is_some() && state.rows.as_ref().unwrap().is_empty());
        assert!(!state.can_delete_all());
        let partial = state.begin();
        state.apply(
            partial,
            Ok(Snapshot {
                summary: Ok(Summary::default()),
                rows: Err(anyhow::anyhow!("search failed")),
            }),
        );
        assert!(state.summary.is_some() && state.rows.is_none());
    }
}
