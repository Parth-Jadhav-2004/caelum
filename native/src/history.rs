//! SQLite schema and JSON Lines exports are shared with the previous desktop.
use crate::{
    config::Desktop,
    profile::{Profile, open_private},
};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, Days, Local, NaiveDate, Utc};
use rusqlite::{Connection, Result as SqlResult, Row, params};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::{BufWriter, Write},
    path::Path,
    time::Duration,
};

#[derive(Clone, Serialize, Default)]
pub struct Entry {
    pub id: String,
    pub created_at: String,
    pub final_transcript: String,
    pub duration_ms: f64,
    pub word_count: i64,
    pub latency_ms: f64,
    pub stt_model: String,
    pub cleanup_model: String,
    pub refined: u8,
    pub copied: u8,
    pub estimated_stt_usd: Option<f64>,
    pub hourly_rate: f64,
    pub engine: String,
    pub language: String,
}

impl Entry {
    fn read(r: &Row<'_>) -> SqlResult<Self> {
        Ok(Self {
            id: r.get("id")?,
            created_at: r.get("created_at")?,
            final_transcript: r.get("final_transcript")?,
            duration_ms: r.get("duration_ms")?,
            word_count: r.get("word_count")?,
            latency_ms: r.get("latency_ms")?,
            stt_model: r.get("stt_model")?,
            cleanup_model: r.get("cleanup_model")?,
            refined: r.get("refined")?,
            copied: r.get("copied")?,
            estimated_stt_usd: r.get("estimated_stt_usd")?,
            hourly_rate: r.get("hourly_rate")?,
            engine: r.get("engine")?,
            language: r.get("language")?,
        })
    }
}
#[derive(Clone, Default, Serialize)]
pub struct Summary {
    pub sessions: i64,
    pub words: i64,
    pub total_words: i64,
    pub today_words: i64,
    pub week_words: i64,
    pub month_words: i64,
    pub duration_ms: f64,
    pub wpm: f64,
    pub latency_ms: f64,
    pub estimated_stt_usd: f64,
    pub unpriced_sessions: i64,
    pub daily: BTreeMap<NaiveDate, i64>,
    pub activity: BTreeMap<NaiveDate, i64>,
}
pub struct History {
    db: Connection,
}

// Guard the aggregate itself. Filtering its input still scans every dictation
// on each open, even when the lifetime total has already been seeded.
const SEED_TOTALS: &str = "INSERT OR IGNORE INTO usage_totals
    SELECT 1, (SELECT COALESCE(SUM(word_count), 0) FROM dictations)
    WHERE NOT EXISTS(SELECT 1 FROM usage_totals WHERE singleton=1)";

impl History {
    pub fn open(profile: &Profile) -> Result<Self> {
        let path = profile.data.join("history.sqlite3");
        if open_private(&path, true)?.is_none() {
            let file = tempfile::NamedTempFile::new_in(&profile.data)?;
            match file.persist_noclobber(&path) {
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    open_private(&path, true)?;
                }
                other => {
                    other?;
                }
            }
        }
        let mut db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(3))?;
        db.execute_batch("PRAGMA secure_delete=ON; PRAGMA trusted_schema=OFF;")?;
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS dictations(
            id TEXT PRIMARY KEY,created_at TEXT NOT NULL,final_transcript TEXT NOT NULL,
            duration_ms REAL NOT NULL,word_count INTEGER NOT NULL,latency_ms REAL NOT NULL,
            stt_model TEXT NOT NULL,cleanup_model TEXT NOT NULL,refined INTEGER NOT NULL,
            copied INTEGER NOT NULL,estimated_stt_usd REAL,hourly_rate REAL NOT NULL);
            CREATE INDEX IF NOT EXISTS history_date ON dictations(created_at);
            CREATE TABLE IF NOT EXISTS usage_totals(singleton INTEGER PRIMARY KEY CHECK(singleton=1),words INTEGER NOT NULL);")?;
        for (name, default) in [("engine", "online"), ("language", "auto")] {
            if !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('dictations') WHERE name=?)",
                [name],
                |r| r.get::<_, bool>(0),
            )? {
                tx.execute_batch(&format!(
                    "ALTER TABLE dictations ADD COLUMN {name} TEXT NOT NULL DEFAULT '{default}'"
                ))?;
            }
        }
        // Seed exactly once before pruning, including upgrades from the old schema.
        tx.execute(SEED_TOTALS, [])?;
        tx.commit()?;
        Ok(Self { db })
    }
    pub fn prune(&self, options: &Desktop) -> Result<()> {
        if !options.history_forever {
            let cutoff = Utc::now() - Days::new(options.retention_days as u64);
            self.db.execute(
                "DELETE FROM dictations WHERE created_at < ?",
                [cutoff.to_rfc3339()],
            )?;
        }
        Ok(())
    }
    pub fn record(
        &mut self,
        mut entry: Entry,
        captured_with_history: bool,
        current: &Desktop,
    ) -> Result<bool> {
        if !captured_with_history
            || !current.history_enabled
            || entry.final_transcript.trim().is_empty()
        {
            return Ok(false);
        }
        self.prune(current)?;
        entry.word_count = entry.final_transcript.split_whitespace().count() as i64;
        entry.created_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
        entry.duration_ms = entry.duration_ms.max(0.);
        let rate = current.stt_usd_per_hour;
        if entry.engine == "local" {
            entry.hourly_rate = 0.;
            entry.estimated_stt_usd = Some(0.);
            entry.cleanup_model.clear();
            entry.refined = 0;
        } else {
            entry.hourly_rate = rate;
            entry.estimated_stt_usd = (rate > 0.).then_some(rate * entry.duration_ms / 3_600_000.);
        }
        let tx = self.db.transaction()?;
        let inserted=tx.execute("INSERT OR IGNORE INTO dictations
            (id,created_at,final_transcript,duration_ms,word_count,latency_ms,stt_model,cleanup_model,refined,copied,estimated_stt_usd,hourly_rate,engine,language)
            VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![entry.id,entry.created_at,entry.final_transcript,entry.duration_ms,entry.word_count,entry.latency_ms,
                entry.stt_model,entry.cleanup_model,entry.refined,entry.copied,entry.estimated_stt_usd,entry.hourly_rate,entry.engine,entry.language])?;
        if inserted == 1 {
            tx.execute(
                "UPDATE usage_totals SET words=words+? WHERE singleton=1",
                [entry.word_count],
            )?;
        }
        tx.commit()?;
        Ok(inserted == 1)
    }
    pub fn search(&self, query: &str, limit: u32) -> Result<Vec<Entry>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT * FROM dictations WHERE (?1='' OR instr(lower(final_transcript),lower(?1))>0)
            ORDER BY created_at DESC LIMIT ?2",
        )?;
        Ok(stmt
            .query_map(params![query, limit], Entry::read)?
            .collect::<SqlResult<Vec<_>>>()?)
    }
    pub fn delete(&self, id: Option<&str>) -> Result<()> {
        self.db
            .execute("DELETE FROM dictations WHERE ?1 IS NULL OR id=?1", [id])?;
        self.db.execute_batch("VACUUM")?;
        Ok(())
    }
    pub fn summary(&self) -> Result<Summary> {
        let mut result=self.db.query_row("SELECT COUNT(*),COALESCE(SUM(word_count),0),COALESCE(SUM(duration_ms),0),
            COALESCE(AVG(latency_ms),0),COALESCE(SUM(estimated_stt_usd),0),COALESCE(SUM(estimated_stt_usd IS NULL),0),
            (SELECT words FROM usage_totals WHERE singleton=1) FROM dictations",[],|r|Ok(Summary{
                sessions:r.get(0)?,words:r.get(1)?,duration_ms:r.get(2)?,latency_ms:r.get(3)?,estimated_stt_usd:r.get(4)?,
                unpriced_sessions:r.get(5)?,total_words:r.get(6)?,..Default::default()
            }))?;
        if result.duration_ms > 0. {
            result.wpm = result.words as f64 * 60_000. / result.duration_ms;
        }
        let today = Local::now().date_naive();
        for i in 0..7 {
            result.daily.insert(today - Days::new(i), 0);
        }
        let mut stmt=self.db.prepare("SELECT date(created_at,'localtime') AS day,SUM(word_count) FROM dictations GROUP BY day")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let Some(text): Option<String> = row.get(0)? else {
                continue;
            };
            let day: NaiveDate = text.parse()?;
            let count: i64 = row.get(1)?;
            result.activity.insert(day, count);
            if day == today {
                result.today_words = count;
            }
            if let Some(slot) = result.daily.get_mut(&day) {
                *slot = count;
                result.week_words += count;
            }
            if day.year() == today.year() && day.month() == today.month() {
                result.month_words += count;
            }
        }
        Ok(result)
    }
    pub fn export(&self, dest: &Path, options: &Desktop) -> Result<usize> {
        ensure!(
            dest.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl")),
            "Choose a .jsonl file for history."
        );
        ensure!(
            !dest.is_symlink() && !dest.exists(),
            "Choose a new export file to avoid overwriting existing data."
        );
        self.prune(options)?;
        let mut tmp =
            tempfile::NamedTempFile::new_in(dest.parent().context("Choose an export folder.")?)?;
        let mut stmt = self
            .db
            .prepare("SELECT * FROM dictations ORDER BY created_at")?;
        let mut count = 0;
        {
            let mut out = BufWriter::new(&mut tmp);
            for item in stmt.query_map([], Entry::read)? {
                serde_json::to_writer(&mut out, &item?)?;
                out.write_all(b"\n")?;
                count += 1;
            }
            out.flush()?;
        }
        ensure!(count > 0, "There are no saved dictations to export.");
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(dest)?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_totals_skip_the_history_scan() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE dictations(word_count INTEGER);
             INSERT INTO dictations VALUES (2), (3), (4);
             CREATE TABLE usage_totals(singleton INTEGER PRIMARY KEY, words INTEGER);",
        )?;
        let mut seed = db.prepare(SEED_TOTALS)?;
        assert_eq!(seed.execute([])?, 1);
        db.execute("DELETE FROM dictations WHERE word_count=2", [])?;
        seed.reset_status(rusqlite::StatementStatus::FullscanStep);
        assert_eq!(seed.execute([])?, 0);
        assert_eq!(seed.get_status(rusqlite::StatementStatus::FullscanStep), 0);
        let words: i64 = db.query_row("SELECT words FROM usage_totals", [], |r| r.get(0))?;
        assert_eq!(words, 9);
        Ok(())
    }

    #[test]
    fn respects_both_privacy_checks_deduplicates_and_retains_lifetime_words() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(dir.path().into())).unwrap();
        let mut h = History::open(&p).unwrap();
        let mut opts = Desktop::default();
        let e = Entry {
            id: "s".into(),
            final_transcript: "A synthetic example".into(),
            engine: "local".into(),
            duration_ms: 3000.,
            ..Default::default()
        };
        assert!(!h.record(e.clone(), false, &opts).unwrap());
        opts.history_enabled = false;
        assert!(!h.record(e.clone(), true, &opts).unwrap());
        opts.history_enabled = true;
        assert!(h.record(e.clone(), true, &opts).unwrap());
        assert!(!h.record(e, true, &opts).unwrap());
        assert_eq!(h.summary().unwrap().total_words, 3);
        assert_eq!(h.summary().unwrap().wpm, 60.);
        assert_eq!(h.search("SYNTH", 10).unwrap().len(), 1);
        assert!(h.search("%", 10).unwrap().is_empty());
        let dest = dir.path().join("export.jsonl");
        assert_eq!(h.export(&dest, &opts).unwrap(), 1);
        assert!(h.export(&dest, &opts).is_err());
        let row: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&dest).unwrap()).unwrap();
        assert_eq!(row["estimated_stt_usd"], 0.);
        assert_eq!(row["word_count"], 3);
        h.delete(Some("s")).unwrap();
        let totals = History::open(&p).unwrap().summary().unwrap();
        assert_eq!(totals.total_words, 3);
        assert_eq!(totals.sessions, 0);
        assert!(dest.exists());
    }
    #[test]
    fn history_search_costs_and_deletion_survive_reopening() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(Some(dir.path().into()))?;
        let mut history = History::open(&profile)?;
        let mut options = Desktop {
            stt_usd_per_hour: 2.0,
            ..Default::default()
        };
        for (engine, text) in [("online", "100% Complete_"), ("local", "another entry")] {
            assert!(history.record(
                Entry {
                    id: engine.into(),
                    engine: engine.into(),
                    final_transcript: text.into(),
                    duration_ms: 1_800_000.0,
                    cleanup_model: "remote".into(),
                    refined: 1,
                    ..Default::default()
                },
                true,
                &options
            )?);
            options.stt_usd_per_hour = 5.0;
        }
        drop(history);
        let history = History::open(&profile)?;
        let rows = history.search("% complete_", 10)?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].estimated_stt_usd, Some(1.0));
        let local = &history.search("another", 1)?[0];
        assert_eq!(local.estimated_stt_usd, Some(0.0));
        assert!(local.cleanup_model.is_empty());
        assert_eq!(local.refined, 0);
        let database = profile.data.join("history.sqlite3");
        assert!(history.export(&database, &options).is_err());
        history.delete(Some("online"))?;
        assert_eq!(history.summary()?.sessions, 1);
        history.delete(None)?;
        assert_eq!(history.summary()?.sessions, 0);
        assert_eq!(History::open(&profile)?.summary()?.total_words, 4);
        Ok(())
    }

    #[test]
    fn upgrade_preserves_release_settings_and_history() -> Result<()> {
        for release in ["v0.3.9", "v0.4.0", "v0.5.8"] {
            let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/upgrades")
                .join(release);
            let dir = tempfile::tempdir()?;
            let profile = Profile::open(Some(dir.path().into()))?;
            let original = std::fs::read(fixtures.join("settings.toml"))?;
            std::fs::write(&profile.settings, &original)?;
            let database = profile.data.join("history.sqlite3");
            Connection::open(&database)?
                .execute_batch(&std::fs::read_to_string(fixtures.join("history.sql"))?)?;
            let mut config = profile.load()?;
            assert_eq!(std::fs::read(&profile.settings)?, original);
            assert_eq!(config.desktop.color_theme, "caelum");
            config.desktop.color_theme = "ocean".into();
            profile.save(&config)?;
            assert_eq!(profile.load()?, config);
            for _ in 0..2 {
                let history = History::open(&profile)?;
                let rows = history.search("", 10)?;
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].final_transcript, "Example historical dictation");
                assert_eq!(rows[0].engine, "online");
                assert_eq!(rows[0].language, "auto");
                assert_eq!(history.summary()?.total_words, 3);
                assert_eq!(
                    history
                        .db
                        .query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))?,
                    "ok"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn upgrades_legacy_rows_before_retention() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(dir.path().into())).unwrap();
        let h = History::open(&p).unwrap();
        h.db.execute_batch("DROP TABLE usage_totals;ALTER TABLE dictations DROP COLUMN engine;ALTER TABLE dictations DROP COLUMN language;
            INSERT INTO dictations VALUES('old','2001-01-01T00:00:00+00:00','sample',5,1,1,'','',0,0,NULL,0)").unwrap();
        drop(h);
        let h = History::open(&p).unwrap();
        assert_eq!(h.search("", 1).unwrap()[0].engine, "online");
        let dest = dir.path().join("expired.jsonl");
        let expiring = Desktop {
            history_forever: false,
            ..Desktop::default()
        };
        assert!(h.export(&dest, &expiring).is_err());
        assert!(!dest.exists());
        assert_eq!(h.summary().unwrap().total_words, 1);
        assert_eq!(h.summary().unwrap().sessions, 0);
    }
}
