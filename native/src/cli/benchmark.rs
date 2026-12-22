//! Numeric WAV replay reports. Audio, reference text and recognition results
//! never go to a report, the clipboard, or dictation history.
use super::option;
use crate::{
    audio::{self, Capture},
    chunks::Chunks,
    config::Config,
    local::Local,
    models,
    online::{Failure, Online, Transcript},
    profile::Profile,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{Arc, LazyLock, atomic::AtomicBool},
    time::{Duration, Instant},
};

pub(super) fn run(p: &Profile, args: &[String]) -> Result<()> {
    let manifest = Path::new(args.first().context("Choose a benchmark manifest.")?);
    validate_options(&args[1..])?;
    let root = manifest.parent().context("Missing fixture directory.")?;
    let fixtures: Vec<Value> = if manifest == Path::new("-") {
        serde_json::from_reader(std::io::stdin().lock())?
    } else {
        serde_json::from_slice(&fs::read(manifest)?)?
    };
    let repeat = option(args, "--repeat").unwrap_or("3").parse::<usize>()?;
    ensure!(
        !fixtures.is_empty() && (1..=20).contains(&repeat),
        "Choose 1–20 repetitions and at least one fixture."
    );
    let engine = option(args, "--engine").unwrap_or("local");
    ensure!(
        matches!(engine, "online" | "local"),
        "Choose local or online."
    );
    let mut cfg = p.load()?;
    let has = |name: &str| args[1..].iter().any(|flag| flag == name);
    let compare = has("--compare");
    if compare {
        ensure!(engine == "local", "Baseline comparison is offline only.");
        for fixture in &fixtures {
            Baseline::read(fixture)?;
        }
    }
    if engine == "online" {
        ensure!(
            has("--allow-upload"),
            "Add --allow-upload to send these audio fixtures to the selected provider."
        );
        ensure!(
            cfg.stt.engine == "online",
            "Choose an online speech service before running an online benchmark."
        );
        ensure!(
            !has("--model") && !has("--threads") && !has("--device"),
            "Model, thread and device overrides are only supported for local benchmarks."
        );
    } else {
        ensure!(
            !has("--allow-upload") && !has("--single-only"),
            "Upload and strategy options are only supported for online benchmarks."
        );
    }
    cfg.stt.engine = engine.into();
    cfg.stt.fallback = "none".into();
    let local = Local::new(p.clone());
    let mut provider = None;
    let stop = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let strategies = if engine == "local" {
        cfg.stt.local_model = option(args, "--model")
            .context("Choose a model with --model.")?
            .into();
        cfg.stt.local_threads = option(args, "--threads").unwrap_or("0").parse()?;
        cfg.stt.local_device = option(args, "--device").unwrap_or("cpu").into();
        cfg.validate()?;
        local.prepare(&cfg.stt, stop.clone())?;
        vec!["single"]
    } else {
        provider = Some(Online::new(p.clone())?);
        if has("--single-only") {
            vec!["single"]
        } else {
            vec!["single", "chunked"]
        }
    };
    let load = start.elapsed().as_secs_f64();
    let mut rows = Vec::new();
    let mut order = strategies.clone();
    for iteration in 0..repeat {
        for fixture in &fixtures {
            let path = root.join(
                fixture["audio"]
                    .as_str()
                    .context("Missing audio filename.")?,
            );
            let pcm = Arc::new(audio::fixture(&path)?);
            ensure!(
                !pcm.is_empty()
                    && pcm.len() <= cfg.app.max_recording_seconds as usize * audio::RATE,
                "Fixture length outside configured limits."
            );
            let reference = fixture["reference"]
                .as_str()
                .map(|r| fs::read_to_string(root.join(r)))
                .transpose()?;
            let baseline = compare.then(|| Baseline::read(fixture)).transpose()?;
            for &strategy in &order {
                let online = provider.as_ref().map(Online::metered);
                cfg.app.strategy = strategy.into();
                let chunks = if let Some(client) = &online
                    && strategy == "chunked"
                {
                    replay_chunks(&cfg, &path, client)?
                } else {
                    None
                };
                let mut row = json!({"iteration":iteration,"strategy":strategy,
                    "fixture":fixture["id"].as_str().unwrap_or("unnamed"),"audio_seconds":pcm.len() as f64/audio::RATE as f64,
                    "first_decode":rows.is_empty()});
                let began = Instant::now();
                let raw = match &online {
                    Some(o) => chunks
                        .and_then(|c| c.finish(&pcm, &stop))
                        .map_or_else(|| o.recognize(&cfg.stt, &pcm, 0, &stop), Ok),
                    None => local.transcribe(&cfg, pcm.clone(), stop.clone()),
                };
                let recognition = began.elapsed();
                let result = raw.and_then(|transcript| {
                    let (text, refined) = match &online {
                        Some(o) => o.cleanup(
                            &cfg.cleanup,
                            &transcript.text,
                            if transcript.language.is_empty() {
                                &cfg.stt.language
                            } else {
                                &transcript.language
                            },
                            &stop,
                            || {},
                        )?,
                        None if compare => (
                            crate::quality::offline(
                                &transcript.text,
                                if transcript.language.is_empty() {
                                    &cfg.stt.language
                                } else {
                                    &transcript.language
                                },
                                &cfg.cleanup.replacements,
                            ),
                            false,
                        ),
                        None => (transcript.text.clone(), false),
                    };
                    let ready = began.elapsed().as_secs_f64() * 1000.;
                    row["release_to_ready_ms"] = json!(ready);
                    row["recognition_ms"] = json!(recognition.as_secs_f64() * 1000.);
                    if let Some(stats) = local.loaded() {
                        row["decode_ms"] = json!(stats.decode_ms);
                    }
                    record_scores(&mut row, &transcript, &text, fixture, reference.as_deref());
                    if let Some(previous) = &baseline {
                        previous.score(&mut row, &transcript.text, &text, reference.as_deref());
                    }
                    row["refined"] = json!(refined);
                    Ok(())
                });
                row["error"] = json!(result.is_err());
                if let Err(e) = result {
                    row["error_kind"] = json!(if e == Failure::MissingModel {
                        "local_setup"
                    } else {
                        e.kind()
                    });
                }
                let (calls, bytes) = online.as_ref().map_or((0, 0), Online::counts);
                row["http_calls"] = json!(calls);
                row["uploaded_audio_bytes"] = json!(bytes);
                rows.push(row);
            }
        }
        order.reverse();
    }
    let device = local.loaded().map(|d| d.device);
    let local_model = models::find(&cfg.stt.local_model);
    let mut summary = if engine == "local" {
        let mut metrics = summary(&rows.iter().collect::<Vec<_>>());
        metrics["load_seconds"] = json!(load);
        let app = models::peak_rss_mb();
        let worker = local.loaded().and_then(|l| l.worker_peak_mb);
        metrics["app_peak_rss_mb"] = json!(app);
        metrics["worker_peak_rss_mb"] = json!(worker);
        // The two high-water marks need not have occurred at the same time.
        metrics["peak_rss_mb"] = json!(app.map(|peak| peak + worker.unwrap_or_default()));
        metrics["rss_measurement"] =
            json!("sum of process peaks in MiB, excluding GPU device memory");
        metrics
    } else {
        let mut metrics = json!({});
        for strategy in strategies {
            let runs = rows
                .iter()
                .filter(|r| r["strategy"] == strategy)
                .collect::<Vec<_>>();
            metrics[strategy] = summary(&runs);
        }
        metrics
    };
    let threads = if cfg.stt.local_threads == 0 {
        models::logical_cores().saturating_sub(1).clamp(1, 4)
    } else {
        cfg.stt.local_threads as usize
    };
    let measurement = if compare {
        "offline recognition and final formatting compared with a supplied baseline"
    } else if engine == "local" {
        "complete clip release to text ready, no cleanup or insertion"
    } else {
        "release to text ready including cleanup, excluding insertion"
    };
    let mut report = json!({
        "engine": engine,
        "model": if engine == "local" { &cfg.stt.local_model } else { &cfg.stt.model },
        "device": device,
        "load_seconds": load,
        "measured_at": chrono::Utc::now(),
        "hardware": {
            "arch": std::env::consts::ARCH,
            "logical_cpus": models::logical_cores(),
            "threads": threads,
            "device": device,
        },
        "versions": { "caelum": crate::updates::embedded_version() },
        "default_strategy": "single",
        "measurement": measurement,
        "runs": rows,
    });
    report["summary"] = summary.take();
    if engine == "local"
        && let Some(model) = local_model
    {
        report["revision"] = json!(model.revision);
    }
    let output = option(args, "--output").unwrap_or("benchmark-results.json");
    fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    println!("Wrote {} runs to {output}.", rows.len());
    println!("{}", serde_json::to_string_pretty(&report["summary"])?);
    if compare {
        let differences = rows
            .iter()
            .filter(|r| {
                r["error"] != false
                    || r["comparison"]["raw"]["identical"] != true
                    || r["comparison"]["final"]["identical"] != true
            })
            .count();
        ensure!(
            differences == 0,
            "{differences} runs differ from the baseline. Review the numeric report."
        );
    }
    Ok(())
}

fn validate_options(args: &[String]) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        ensure!(seen.insert(flag), "Duplicate benchmark argument.");
        match flag.as_str() {
            "--allow-upload" | "--single-only" | "--compare" => (),
            "--engine" | "--model" | "--threads" | "--device" | "--repeat" | "--output" => {
                ensure!(
                    iter.next()
                        .is_some_and(|s| !s.is_empty() && !s.starts_with("--")),
                    "Missing benchmark argument."
                );
            }
            _ => anyhow::bail!("Unknown benchmark argument."),
        }
    }
    Ok(())
}

fn replay_chunks(cfg: &Config, path: &Path, online: &Online) -> Result<Option<Chunks>> {
    let Some(mut chunks) = Chunks::start(cfg, online.clone()) else {
        return Ok(None);
    };
    let mic = Capture::replay(path, &cfg.app, cfg.app.max_recording_seconds)?;
    loop {
        let level = mic.level()?;
        chunks.feed(level, |a, b| mic.chunk(a, b));
        if level.full {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(Some(chunks))
}
fn literal_scores(fixture: &Value, text: &str) -> Value {
    let lower = crate::quality::fold(text);
    let terms = |key: &str| {
        fixture[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
    };
    let exact = terms("expected").filter(|s| text.contains(s)).count();
    let unintended = terms("unexpected")
        .filter(|s| lower.contains(&crate::quality::fold(s)))
        .count();
    json!({"exact":exact,"unintended":unintended})
}
fn record_scores(
    row: &mut Value,
    raw: &Transcript,
    text: &str,
    fixture: &Value,
    reference: Option<&str>,
) {
    row["raw_literals"] = literal_scores(fixture, &raw.text);
    row["final_literals"] = literal_scores(fixture, text);
    row["raw_wer"] = json!(reference.map(|r| wer(r, &raw.text)));
    row["final_wer"] = if text == raw.text {
        row["raw_wer"].clone()
    } else {
        json!(reference.map(|r| wer(r, text)))
    };
    row["empty_output"] = json!(raw.text.is_empty());
    row["word_timestamps"] = json!(raw.words.len());
    row["language"] = json!(raw.language);
}
/// Compare both boundaries of every clip, including unlabeled speech.
/// Keep all supplied transcripts in memory. The report contains scores only.
struct Baseline<'a> {
    raw: &'a str,
    final_text: &'a str,
}

impl<'a> Baseline<'a> {
    fn read(fixture: &'a Value) -> Result<Self> {
        let baseline = &fixture["baseline"];
        Ok(Self {
            raw: baseline["raw"]
                .as_str()
                .context("Provide the baseline raw transcript.")?,
            final_text: baseline["final"]
                .as_str()
                .context("Provide the baseline final transcript.")?,
        })
    }
    fn score(&self, row: &mut Value, raw: &str, final_text: &str, reference: Option<&str>) {
        let reference = reference.map(words);
        let reference_words = reference.as_ref().map(Vec::len);
        for (key, previous, now) in [
            ("raw", self.raw, raw),
            ("final", self.final_text, final_text),
        ] {
            let before = words(previous);
            let after = words(now);
            let changed = edits(&before, &after);
            let baseline = reference.as_ref().map(|r| edits(r, &before));
            let candidate = if changed == 0 {
                baseline
            } else {
                reference.as_ref().map(|r| edits(r, &after))
            };
            row["comparison"][key] = json!({
                "baseline_words": before.len(),
                "candidate_words": after.len(),
                "edits_vs_baseline": changed,
                "reference_words": reference_words,
                "baseline_edits": baseline,
                "candidate_edits": candidate,
                "identical": previous == now,
                "same_words": before == after,
                "same_first_word": before.first() == after.first(),
                "same_last_word": before.last() == after.last(),
                "word_count_delta": after.len() as i64 - before.len() as i64,
                "repeated_baseline": !before.is_empty() && after.len() > before.len()
                    && after.chunks(before.len()).all(|part| part == before),
                "wer_vs_baseline": changed as f64 / before.len().max(1) as f64,
                "baseline_wer": baseline.zip(reference_words).map(|(e,n)|e as f64 / n.max(1) as f64),
                "wer_increased": baseline.zip(candidate).map(|(old, new)|new > old),
            });
        }
    }
}

fn words(text: &str) -> Vec<String> {
    static PUNCT: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\p{P}").unwrap());
    PUNCT
        .replace_all(&crate::quality::fold(text), "")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn wer(reference: &str, result: &str) -> f64 {
    let (a, b) = (words(reference), words(result));
    edits(&a, &b) as f64 / a.len().max(1) as f64
}

// Removing equal edges avoids a quadratic comparison of an unchanged long dictation.
fn edits(a: &[String], b: &[String]) -> usize {
    let start = a.iter().zip(b).take_while(|(l, r)| l == r).count();
    let (a, b) = (&a[start..], &b[start..]);
    let end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(l, r)| l == r)
        .count();
    let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);
    if a.is_empty() || b.is_empty() {
        return a.len() + b.len();
    }
    let mut row = (0..=b.len()).collect::<Vec<_>>();
    for (i, w) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, v) in b.iter().enumerate() {
            let cost = (row[j] + 1)
                .min(row[j + 1] + 1)
                .min(prev + usize::from(w != v));
            prev = row[j + 1];
            row[j + 1] = cost;
        }
    }
    row[b.len()]
}

fn summary(rows: &[&Value]) -> Value {
    let good = rows
        .iter()
        .filter(|r| r["error"] == false)
        .collect::<Vec<_>>();
    let sum = |key: &str| good.iter().filter_map(|r| r[key].as_f64()).sum::<f64>();
    let total = |key: &str| rows.iter().filter_map(|r| r[key].as_u64()).sum::<u64>();
    let mean = |key: &str| {
        let count = good.iter().filter(|r| r[key].is_number()).count();
        (count > 0).then(|| sum(key) / count as f64)
    };
    let mut waits = good
        .iter()
        .filter_map(|r| r["release_to_ready_ms"].as_f64())
        .collect::<Vec<_>>();
    waits.sort_by(f64::total_cmp);
    let percentile = |p: f64| {
        (!waits.is_empty()).then(|| {
            let x = (waits.len() - 1) as f64 * p / 100.;
            let i = x.floor() as usize;
            waits[i] + (waits[(i + 1).min(waits.len() - 1)] - waits[i]) * x.fract()
        })
    };
    let decode_seconds = sum("decode_ms") / 1000.;
    json!({"mean_wait_ms":mean("release_to_ready_ms"),"p50_ready_ms":percentile(50.),"p90_ready_ms":percentile(90.),
        "p95_ready_ms":percentile(95.),"p95_wait_ms":percentile(95.),"max_ready_ms":waits.last(),
        "realtime_factor":(decode_seconds>0.).then(||sum("audio_seconds")/decode_seconds),
        "mean_raw_wer":mean("raw_wer"),"mean_final_wer":mean("final_wer"),
        "empty_outputs":good.iter().filter(|r|r["empty_output"]==true).count(),
        "error_rate":(rows.len()-good.len()) as f64/rows.len().max(1) as f64,
        "uploaded_audio_bytes":total("uploaded_audio_bytes"),"http_calls":total("http_calls")})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upload_must_be_an_independent_boolean_switch() {
        let valid = |parts: &[&str]| {
            validate_options(&parts.iter().map(|s| s.to_string()).collect::<Vec<_>>()).is_ok()
        };
        assert!(valid(&["--engine", "online", "--allow-upload"]));
        assert!(!valid(&[
            "--engine",
            "online",
            "--output",
            "--allow-upload"
        ]));
        assert!(!valid(&["--engine", "online", "--allow-upload", "false"]));
        assert!(!valid(&["--engine", "online", "--engine", "local"]));
    }
    #[test]
    fn comparison_detects_dropped_ends_repeats_and_changed_literals_without_logging_speech() {
        assert!(Baseline::read(&json!({"baseline":{"raw":"partial"}})).is_err());
        let fixture = json!({"baseline":{"raw":"Start at five stop","final":"Start at 5 stop"}});
        let baseline = Baseline::read(&fixture).unwrap();
        let mut row = json!({});
        baseline.score(
            &mut row,
            "at five stop stop stop",
            "Start at 6",
            Some("Start at five stop"),
        );
        let raw = &row["comparison"]["raw"];
        let formatted = &row["comparison"]["final"];
        assert_eq!(raw["same_first_word"], false);
        assert_eq!(raw["word_count_delta"], 1);
        assert_eq!(raw["baseline_words"], 4);
        assert_eq!(raw["candidate_words"], 5);
        assert_eq!(raw["reference_words"], 4);
        assert_eq!(raw["edits_vs_baseline"], 3);
        assert_eq!(raw["baseline_edits"], 0);
        assert_eq!(raw["candidate_edits"], 3);
        assert_eq!(raw["wer_increased"], true);
        assert_eq!(formatted["same_last_word"], false);
        assert_eq!(formatted["identical"], false);
        assert!(!row.to_string().contains("five"));
        baseline.score(&mut row, "start at five stop.", "Start at 5 stop", None);
        assert_eq!(row["comparison"]["raw"]["same_words"], true);
        assert_eq!(row["comparison"]["raw"]["identical"], false);
        assert_eq!(row["comparison"]["final"]["identical"], true);
        assert!(row["comparison"]["raw"]["baseline_wer"].is_null());
        assert!(row["comparison"]["raw"]["candidate_edits"].is_null());
        assert_eq!(row["comparison"]["raw"]["edits_vs_baseline"], 0);
        assert_eq!(edits(&words("word one word"), &words("word word")), 1);
        assert_eq!(edits(&words("word"), &words("word word")), 1);
        assert_eq!(
            edits(
                &words("regression in the middle here"),
                &words("regression near the middle here")
            ),
            1
        );
    }
    #[test]
    fn repeated_complete_phrase_is_visible_even_with_both_boundaries_intact() {
        let phrase = "The meeting begins at ten.";
        let base = Baseline {
            raw: phrase,
            final_text: phrase,
        };
        let duplicate = format!("{phrase} {phrase}");
        let mut row = json!({});
        base.score(&mut row, &duplicate, &duplicate, Some(phrase));
        let raw = &row["comparison"]["raw"];
        assert_eq!(raw["same_first_word"], true);
        assert_eq!(raw["same_last_word"], true);
        assert_eq!(raw["repeated_baseline"], true);
        assert_eq!(raw["wer_increased"], true);
        assert_eq!(raw["wer_vs_baseline"], 1.);
        base.score(&mut row, phrase, phrase, Some(phrase));
        assert_eq!(row["comparison"]["raw"]["repeated_baseline"], false);
    }
    #[test]
    fn interpolate_waits_without_counting_errors_or_unlabelled_clips() {
        let stats = summary(&[
            &json!({"error":false,"release_to_ready_ms":40,"raw_wer":0.1}),
            &json!({"error":false,"release_to_ready_ms":60}),
            &json!({"error":true,"http_calls":1}),
            &json!({"error":true,"http_calls":2}),
        ]);
        assert_eq!(stats["p95_wait_ms"], 59.);
        assert_eq!(stats["error_rate"], 0.5);
        assert_eq!(stats["mean_raw_wer"], 0.1);
        assert_eq!(stats["http_calls"], 3);
        assert_eq!(summary(&[])["mean_wait_ms"], Value::Null);
    }
    #[test]
    fn scoring_retains_case_for_literal_checks_but_ignores_punctuation_for_wer() {
        assert_eq!(wer("It's OK!", "its ok"), 0.);
        assert_eq!(wer("one two", "one three"), 0.5);
        let fixture = json!({"expected":["Caelum","Rust"],"unexpected":["rust","kotlin"]});
        assert_eq!(
            literal_scores(&fixture, "caelum Rust"),
            json!({"exact":1,"unintended":1})
        );
    }
}
