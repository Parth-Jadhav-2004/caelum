//! Bounded upload workers. Audio before the first speech indication stays in
//! its original sample coordinates. Ambiguous seams use a single whole request.
use crate::{
    audio::{Level, RATE},
    config::Config,
    online::{Failure, Online, Transcript, Word, check},
};
use async_channel::{Receiver, Sender};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

struct Job {
    start: usize,
    pcm: Vec<i16>,
}
type Reply = Result<Transcript, Failure>;
pub struct Chunks {
    step: usize,
    overlap: usize,
    last: usize,
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
    stop: Arc<AtomicBool>,
}
impl Drop for Chunks {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.jobs.close();
    }
}
impl Chunks {
    pub(crate) fn enabled(cfg: &Config) -> bool {
        cfg.app.strategy == "chunked" && cfg.stt.engine == "online" && cfg.stt.fallback == "none"
    }

    pub fn start(cfg: &Config, online: Online) -> Option<Self> {
        if !Self::enabled(cfg) {
            return None;
        }
        let (jobs, rx) = async_channel::unbounded::<Job>();
        let (tx, replies) = async_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        for _ in 0..cfg.stt.concurrency {
            let (rx, tx, stop, online, stt) = (
                rx.clone(),
                tx.clone(),
                stop.clone(),
                online.clone(),
                cfg.stt.clone(),
            );
            thread::spawn(move || {
                while let Ok(job) = rx.recv_blocking() {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    let reply = online.recognize(&stt, &job.pcm, job.start, &stop);
                    if tx.send_blocking(reply).is_err() {
                        return;
                    }
                }
            });
        }
        Some(Self {
            step: (cfg.stt.chunk_seconds * RATE as f64) as usize,
            overlap: (cfg.stt.overlap_seconds * RATE as f64) as usize,
            last: 0,
            jobs,
            replies,
            stop,
        })
    }
    pub fn feed(&mut self, level: Level, chunk: impl Fn(usize, usize) -> Vec<i16>) {
        if !level.audible() {
            return;
        }
        while self.last + self.step <= level.samples {
            let start = self.last.saturating_sub(self.overlap);
            let end = self.last + self.step;
            let _ = self.jobs.try_send(Job {
                start,
                pcm: chunk(start, end),
            });
            self.last = end;
        }
    }
    pub fn finish(self, pcm: &[i16], cancelled: &AtomicBool) -> Option<Transcript> {
        if self.last == 0 || pcm.len() < self.last {
            return None;
        }
        let tail = pcm.len() - self.last;
        if tail > 0 && tail < RATE / 2 {
            return None;
        }
        if tail > 0 {
            let start = self.last.saturating_sub(self.overlap);
            self.jobs
                .try_send(Job {
                    start,
                    pcm: pcm[start..].into(),
                })
                .ok()?;
        }
        self.jobs.close();
        let mut chunks = Vec::new();
        loop {
            check(cancelled).ok()?;
            match self.replies.try_recv() {
                Ok(Ok(t)) => chunks.push(t),
                Ok(Err(_)) => return None,
                Err(async_channel::TryRecvError::Closed) => break,
                Err(async_channel::TryRecvError::Empty) => {
                    thread::park_timeout(std::time::Duration::from_millis(10))
                }
            }
        }
        if chunks.len() != self.last / self.step + usize::from(tail > 0) {
            return None;
        }
        merge(chunks)
    }
}

fn same(a: &Word, b: &Word, anchor: bool) -> bool {
    if (a.start - b.start).abs() >= 0.35 {
        return false;
    }
    // A punctuation-only token can continue a verified word match, but
    // cannot establish the overlap on its own.
    let token = |w: &Word| crate::quality::words(&w.word).concat();
    let first = token(a);
    (!anchor || !first.is_empty()) && first == token(b)
}
fn merge(mut chunks: Vec<Transcript>) -> Option<Transcript> {
    chunks.sort_by_key(|c| c.start);
    let single = chunks.len() == 1;
    let mut chunks = chunks.into_iter();
    let mut merged = chunks.next()?;
    if single {
        return Some(merged);
    }
    for next in chunks {
        let mut candidates = (2..=merged.words.len().min(next.words.len())).filter(|&n| {
            merged.words[merged.words.len() - n..]
                .iter()
                .zip(&next.words)
                .enumerate()
                .all(|(index, (a, b))| same(a, b, index == 0))
        });
        let overlap = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        merged.words.extend(next.words.into_iter().skip(overlap));
    }
    merged.text = merged
        .words
        .iter()
        .map(|w| w.word.trim())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned();
    Some(merged)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn chunk(start: usize, words: &[(&str, f64)]) -> Transcript {
        Transcript {
            start,
            words: words
                .iter()
                .map(|(s, t)| Word {
                    word: s.to_string(),
                    start: *t,
                    end: t + 0.1,
                })
                .collect(),
            ..Default::default()
        }
    }
    #[test]
    fn require_one_unique_physical_overlap() {
        let a = chunk(0, &[("a", 0.), ("test", 1.), ("one", 1.5)]);
        let b = chunk(10, &[("Test", 1.1), ("one", 1.5), ("two", 2.)]);
        assert_eq!(merge(vec![b, a.clone()]).unwrap().text, "a test one two");
        let late = chunk(10, &[("test", 3.), ("one", 3.5)]);
        assert!(merge(vec![a, late]).is_none());
        let repeated = chunk(0, &[("a", 0.), ("a", 0.1), ("a", 0.2)]);
        assert!(merge(vec![repeated.clone(), repeated]).is_none());
    }
    #[test]
    fn punctuation_can_continue_but_not_begin_an_overlap() {
        let first = chunk(0, &[("Before", 0.), ("Straße", 1.), ("!", 1.2)]);
        let second = chunk(10, &[("STRASSE", 1.1), (".", 1.25), ("after", 2.)]);
        assert_eq!(
            merge(vec![first, second]).unwrap().text,
            "Before Straße ! after"
        );
        let first = chunk(0, &[("!", 1.), ("same", 1.25)]);
        let second = chunk(10, &[(".", 1.1), ("same", 1.2), ("after", 2.)]);
        assert!(merge(vec![first, second]).is_none());
    }
    #[test]
    fn overlap_timestamps_keep_the_strict_threshold() {
        let a = chunk(0, &[("first", 0.), ("second", 0.5)]);
        let b = chunk(10, &[("first", 0.35), ("second", 0.51)]);
        assert!(merge(vec![a.clone(), b]).is_none());
        let parsed: f64 = serde_json::from_str("0.3499999999999999").unwrap();
        assert_eq!(parsed, 0.3499999999999999);
        let c = chunk(10, &[("first", parsed), ("second", 0.51)]);
        assert_eq!(merge(vec![a, c]).unwrap().text, "first second");
    }
    #[test]
    fn delayed_gate_keeps_original_boundaries() {
        let (tx, rx) = async_channel::unbounded();
        let mut chunks = Chunks {
            step: 1000,
            overlap: 200,
            last: 0,
            jobs: tx,
            replies: async_channel::unbounded().1,
            stop: Arc::new(AtomicBool::new(false)),
        };
        let mut level = Level {
            samples: 2700,
            speech: 1279,
            ..Default::default()
        };
        chunks.feed(level, |_, _| panic!("silence cannot be uploaded"));
        level.speech += 1;
        chunks.feed(level, |a, b| vec![0; b - a]);
        assert_eq!(rx.try_recv().unwrap().start, 0);
        let job = rx.try_recv().unwrap();
        assert_eq!((job.start, job.pcm.len()), (800, 1200));
        assert!(rx.is_empty());
    }
}
