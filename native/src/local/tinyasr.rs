//! Full-context recognition of finished audio. Each pack stays compressed on disk.
use super::{Failure, Speech, Transcript, bounded_phrases, check};
use crate::{audio::RATE, models::Model, online::Word};
use anyhow::{Result, ensure};
use flate2::read::GzDecoder;
use std::{fs::File, io::Read, path::Path, sync::atomic::AtomicBool};
use tinyasr::{DEFAULT_BEAM, DEFAULT_CONTEXT_SCORE, Files, Models, Transcription, lid};

const _: () = assert!(RATE == tinyasr::SAMPLE_RATE as usize);

pub(super) struct TinyAsr {
    models: Models,
    language: Language,
    hints: Vec<String>,
}

enum Language {
    Fixed(String),
    Detect(Box<lid::Model>),
}

fn base(code: &str) -> &str {
    code.split(['-', '_']).next().unwrap_or_default()
}

// Drop trailing subtags one at a time so zh-Hant-TW finds zh-Hant before zh.
fn resolve<'a>(codes: &[&'a str], requested: &str) -> Option<&'a str> {
    let normalized = requested.replace('_', "-");
    let mut tag = normalized.as_str();
    loop {
        if let Some(&code) = codes
            .iter()
            .find(|c| c.replace('_', "-").eq_ignore_ascii_case(tag))
        {
            return Some(code);
        }
        let Some((prefix, _)) = tag.rsplit_once('-') else {
            return codes
                .iter()
                .copied()
                .find(|c| base(c).eq_ignore_ascii_case(tag));
        };
        tag = prefix;
    }
}

fn hints(vocabulary: &str) -> Vec<String> {
    // Combining marks and join controls can be part of a single written word.
    static SEPARATOR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[^\p{L}\p{M}\p{N}\p{Join_Control}_]+").unwrap()
    });
    bounded_phrases(vocabulary, &SEPARATOR)
}

fn unpack(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    GzDecoder::new(File::open(path)?)
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Oversized TinyASR file.");
    Ok(bytes)
}

impl TinyAsr {
    pub(super) fn load(entry: &Model, dir: &Path, cfg: &Speech) -> Result<Self> {
        let mut models = Models::load(Files {
            asr: &unpack(&entry.file(dir, "model")?, 96 << 20)?,
            // TinyASR reads v5/v6 tensors directly. The bundled Sherpa graph
            // uses different tensor names and cannot be used by this reader.
            vad: &unpack(&entry.file(dir, "vad")?, 8 << 20)?,
        })
        .map_err(anyhow::Error::msg)?;
        models.set_threads(cfg.decoder_threads());
        let codes = models.langs();
        ensure!(
            entry.languages.iter().all(|l| resolve(&codes, l).is_some()),
            "Incompatible TinyASR language pack."
        );
        let language = if !cfg.language.is_empty() {
            Language::Fixed(
                resolve(&codes, &cfg.language)
                    .ok_or(Failure::UnsupportedLanguage)?
                    .into(),
            )
        } else if entry.files.iter().any(|w| w.role == "lid") {
            let mut detector = lid::Model::from_bytes(&unpack(&entry.file(dir, "lid")?, 16 << 20)?)
                .map_err(anyhow::Error::msg)?;
            detector.set_threads(cfg.decoder_threads());
            Language::Detect(Box::new(detector))
        } else {
            // Several spellings of a single language (e.g. zh-Hans, zh-Hant)
            // sound alike. The pack lists its default writing system first.
            Language::Fixed(codes[0].into())
        };
        Ok(Self {
            models,
            language,
            hints: hints(&cfg.vocabulary),
        })
    }

    pub(super) fn decode(&self, samples: &[f32], stop: &AtomicBool) -> super::Result<Transcript> {
        // Caelum has already selected speech regions. Limit detection to this pack.
        let code = match &self.language {
            Language::Fixed(code) => code.clone(),
            Language::Detect(detector) => {
                detector
                    .detect(samples, &self.models.langs())
                    .ok_or(Failure::LocalDecode)?
                    .0
            }
        };
        check(stop)?;
        let mut pass = Transcription::new(&self.models, &code, DEFAULT_BEAM)
            .map_err(|_| Failure::LocalDecode)?;
        pass.set_context_phrases(
            &self.hints.iter().map(String::as_str).collect::<Vec<_>>(),
            DEFAULT_CONTEXT_SCORE,
        );
        pass.push(samples);
        pass.finish();
        let duration = samples.len() as f64 / RATE as f64;
        let mut result = Transcript {
            language: base(&code).into(),
            ..Default::default()
        };
        for piece in pass {
            check(stop)?;
            for word in piece {
                append(&mut result, word, duration);
            }
        }
        Ok(result)
    }
}

fn append(result: &mut Transcript, word: tinyasr::Word, duration: f64) {
    if !word.join && !result.text.is_empty() {
        result.text.push(' ');
    }
    result.text.push_str(&word.text);
    let start = f64::from(word.start);
    let end = f64::from(word.end);
    if (0.0..duration).contains(&start) && end.is_finite() && end >= start {
        result.words.push(Word {
            word: word.text,
            start,
            end: end.min(duration),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models;

    #[test]
    fn every_pack_is_an_independent_cpu_download() {
        let packs = models::catalog()
            .iter()
            .filter(|m| m.runtime == "tinyasr")
            .collect::<Vec<_>>();
        assert_eq!(packs.len(), 38);
        for m in packs {
            assert!(m.auto_language && !m.retired() && !m.supports_cuda_worker());
            assert_eq!(m.tier, "more");
            assert_eq!(m.download_bytes, m.disk_bytes);
            let name = m.id.strip_prefix("tinyasr-").unwrap();
            assert_eq!(m.files[0].path, format!("{name}.tzf.gz"));
            assert_eq!(m.files[0].role, "model");
            assert_eq!(m.files[1].role, "vad");
            assert_eq!(m.files[1].path, "silero_vad.onnx.gz");
            // Kurdish also distinguishes Kurmanji and Sorani by speech.
            if m.languages.len() > 1 || name == "ku" {
                assert_eq!(m.files.len(), 3);
                assert_eq!(m.files[2].role, "lid");
                assert_eq!(m.files[2].path, "tinylid.bin.gz");
            } else {
                assert_eq!(m.files.len(), 2);
            }
        }
    }

    #[test]
    fn language_choice_stays_inside_the_pack_and_respects_script() {
        let codes = ["zh-Hans", "zh-Hant"];
        assert_eq!(resolve(&codes, "zh"), Some("zh-Hans"));
        assert_eq!(resolve(&codes, "ZH_hant"), Some("zh-Hant"));
        assert_eq!(resolve(&codes, "zh-Hant-TW"), Some("zh-Hant"));
        assert_eq!(resolve(&codes, "ZH_hant_HK"), Some("zh-Hant"));
        assert_eq!(resolve(&["sr", "sr_latn"], "sr-Latn-RS"), Some("sr_latn"));
        assert_eq!(resolve(&codes, "en"), None);
        assert_eq!(resolve(&["hi", "mr", "ur"], "hi-IN"), Some("hi"));
    }

    #[test]
    fn hints_keep_marks_and_join_controls_inside_words() {
        let words = "दिल्ली, मुंबई, दिल्ली\nCafe\u{301}, می\u{200c}روم";
        assert_eq!(
            hints(words),
            ["दिल्ली", "मुंबई", "Cafe\u{301}", "می\u{200c}روم"]
        );
        assert_eq!(hints(&"語".repeat(5000)), ["語".repeat(128)]);
    }

    #[test]
    fn joined_units_keep_punctuation_and_clamp_padded_timestamps() {
        let mut result = Transcript::default();
        for (text, join, start, end) in [
            ("Hello", false, 0., 0.3),
            ("你", false, 0.3, 0.6),
            ("好。", true, 0.6, 1.02),
        ] {
            append(
                &mut result,
                tinyasr::Word {
                    text: text.into(),
                    join,
                    start,
                    end,
                },
                1.,
            );
        }
        assert_eq!(result.text, "Hello 你好。");
        assert_eq!(result.words.len(), 3);
        assert_eq!(result.words[2].end, 1.);
    }
}
