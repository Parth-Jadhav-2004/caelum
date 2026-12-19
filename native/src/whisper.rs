//! CTranslate2 decoding for the existing catalog weights. The front end uses
//! 16 kHz mono PCM, a periodic Hann window and Slaney-normalized mel filters.
use crate::{config::Speech, local::looping, online::Transcript};
use anyhow::{Context, Result, ensure};
use ct2rs_sys::{ComputeType, Config, Device, StorageView, Whisper as Model, WhisperOptions};
use rustfft::{Fft, FftPlanner, num_complex::Complex64};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokenizers::Tokenizer;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod log10;
#[cfg(feature = "packaged-speech")]
mod projection;

const FFT: usize = 400;
const BINS: usize = FFT / 2 + 1;
const HOP: usize = 160;
const FRAMES: usize = 3000;
// Always pad to the original Whisper context. A shorter tensor changes the
// positional encoding and can make Distil-Whisper repeat entire sentences.
struct Mel {
    fft: Arc<dyn Fft<f64>>,
    window: Vec<f32>,
    filters: Vec<[f32; BINS]>,
    #[cfg(feature = "packaged-speech")]
    projection: &'static projection::Projection,
}
impl Mel {
    fn new(bands: usize) -> Result<Self> {
        let logstep = 6.4f64.ln() / 27.;
        let mel_high = 15. + 8f64.ln() / logstep;
        let points: Vec<_> = (0..bands + 2)
            .map(|i| {
                let mel = mel_high * i as f64 / (bands + 1) as f64;
                if mel < 15. {
                    mel * 200. / 3.
                } else {
                    1000. * ((mel - 15.) * logstep).exp()
                }
            })
            .collect();
        let filters = points
            .windows(3)
            .map(|p| {
                std::array::from_fn(|i| {
                    let hz = i as f64 * 40.;
                    let weight = ((hz - p[0]) / (p[1] - p[0])).min((p[2] - hz) / (p[2] - p[1]))
                        * 2.
                        / (p[2] - p[0]);
                    weight.max(0.) as f32
                })
            })
            .collect();
        let window = (0..FFT)
            .map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / FFT as f64).cos()) as f32)
            .collect();
        Ok(Self {
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window,
            filters,
            #[cfg(feature = "packaged-speech")]
            projection: projection::Projection::get()?,
        })
    }
    // The reference window multiply is float32. Its FFT uses double
    // precision and rounds each complex component before taking abs() ** 2.
    // Retain those rounding points even for a quantized decoder.
    fn bin_power(bin: Complex64) -> f32 {
        let (x, y) = (bin.re.abs() as f32, bin.im.abs() as f32);
        let scale = x.max(y);
        if scale == 0. {
            return 0.;
        }
        let ratio = x.min(y) / scale;
        let magnitude = scale * ratio.mul_add(ratio, 1.).sqrt();
        magnitude * magnitude
    }

    fn features(&self, samples: &[f32]) -> Features {
        // The reference extractor appends one hop for reflection and peak
        // normalization. Only the preceding, complete frames are decoded.
        let frames = samples.len() / HOP;
        let width = frames + 1;
        let mut spectra = Vec::with_capacity(width);
        let mut frame = [Complex64::default(); FFT];
        let mut scratch = vec![Complex64::default(); self.fft.get_inplace_scratch_len()];
        for t in 0..width {
            for (i, z) in frame.iter_mut().enumerate() {
                let pos = (t * HOP + i).abs_diff(FFT / 2);
                *z = Complex64::new(
                    f64::from(samples.get(pos).copied().unwrap_or_default() * self.window[i]),
                    0.,
                );
            }
            self.fft.process_with_scratch(&mut frame, &mut scratch);
            spectra.push(std::array::from_fn::<_, BINS, _>(|i| {
                Self::bin_power(frame[i])
            }));
        }
        let mut out = vec![0.; self.filters.len() * width];
        #[cfg(feature = "packaged-speech")]
        self.projection.apply(&self.filters, &spectra, &mut out);
        // A source-only portable build can still run without packaged libraries.
        #[cfg(not(feature = "packaged-speech"))]
        for (band, filter) in out.chunks_exact_mut(width).zip(&self.filters) {
            for (i, &weight) in filter.iter().enumerate().filter(|(_, w)| **w != 0.) {
                for (power, bins) in band.iter_mut().zip(&spectra) {
                    *power = weight.mul_add(bins[i], *power);
                }
            }
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let log10 = if log10::use_svml() {
            log10::log_power
        } else {
            f32::log10
        };
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let log10 = f32::log10;
        let mut peak = f32::NEG_INFINITY;
        for power in &mut out {
            *power = log10(power.max(1e-10));
            peak = peak.max(*power);
        }
        for x in &mut out {
            *x = ((*x).max(peak - 8.) + 4.) / 4.;
        }
        Features { data: out, frames }
    }
}

struct Features {
    // Rows are mel bands. The last column is for language detection only.
    data: Vec<f32>,
    frames: usize,
}
impl Features {
    fn window(&self, start: usize, detect: bool) -> Vec<f32> {
        let stride = self.frames + 1;
        let count = (self.frames + usize::from(detect) - start).min(FRAMES);
        // Pad the *normalized features* with zero. Feeding an extended PCM
        // silence instead changes their absolute value and can change words.
        let mut padded = vec![0.; self.data.len() / stride * FRAMES];
        for (target, band) in padded
            .as_chunks_mut::<FRAMES>()
            .0
            .iter_mut()
            .zip(self.data.chunks_exact(stride))
        {
            target[..count].copy_from_slice(&band[start..start + count]);
        }
        padded
    }
}

const LOG_PROBABILITY: f32 = -1.;
const NO_SPEECH: f32 = 0.6;
const COMPRESSION: f64 = 2.4;

struct Hypothesis {
    ids: Vec<u32>,
    log_probability: f32,
    no_speech: f32,
    repetitive: bool,
    temperature: f32,
}
impl Hypothesis {
    fn silent(&self) -> bool {
        self.no_speech > NO_SPEECH && self.log_probability <= LOG_PROBABILITY
    }

    fn retry(&self) -> bool {
        !(self.no_speech > NO_SPEECH && self.log_probability < LOG_PROBABILITY)
            && (self.repetitive || self.log_probability < LOG_PROBABILITY)
    }

    fn better_than(&self, other: &Self) -> bool {
        if self.repetitive != other.repetitive {
            !self.repetitive
        } else {
            self.log_probability > other.log_probability
        }
    }
}

fn compressed_repetition(text: &str) -> Result<bool> {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes())?;
    Ok(text.len() as f64 > COMPRESSION * encoder.finish()?.len() as f64)
}

// Whisper timestamps advance in 20 ms steps (two mel frames). Two adjacent
// timestamps separate segments. An unfinished tail must be decoded again
// from the boundary, without re-emitting the words before that boundary.
fn segments(ids: &[u32], timestamp: u32, frames: usize) -> (Vec<&[u32]>, usize) {
    let mut spans = Vec::new();
    let mut from = 0;
    for (i, pair) in ids.windows(2).enumerate() {
        if pair[0] >= timestamp && pair[1] >= timestamp {
            spans.push(&ids[from..=i]);
            from = i + 1;
        }
    }
    let complete = matches!(ids, [.., a, b] if *a < timestamp && *b >= timestamp);
    if from == 0 || complete {
        spans.push(&ids[from..]);
        return (spans, frames);
    }
    let position = (ids[from - 1] - timestamp) as usize * 2;
    (spans, position.min(frames))
}

fn require_active(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Relaxed), "Transcription cancelled.");
    Ok(())
}

// Older Systran tokenizers stop at <|notimestamps|>. CTranslate2 still
// generates timestamp IDs from the package's full vocabulary.txt.
fn first_timestamp(dir: &Path, tokenizer: &Tokenizer) -> Result<u32> {
    if let Some(id) = tokenizer.token_to_id("<|0.00|>") {
        return Ok(id);
    }
    let marker = tokenizer
        .token_to_id("<|notimestamps|>")
        .context("Missing timestamp marker.")?;
    let vocabulary = std::fs::read_to_string(dir.join("vocabulary.txt"))?;
    let mut entries = vocabulary.lines().skip(marker as usize);
    ensure!(
        entries.next() == Some("<|notimestamps|>") && entries.next() == Some("<|0.00|>"),
        "Inconsistent Whisper timestamp vocabulary."
    );
    Ok(marker + 1)
}

pub struct Whisper {
    model: Model,
    tokenizer: Tokenizer,
    timestamp: u32,
    mel: Mel,
    dir: PathBuf,
    threads: i32,
    auto: bool,
    gpu: bool,
    prompt: Vec<String>,
}
impl Whisper {
    fn model(dir: &Path, threads: i32, gpu: bool) -> Result<Model> {
        let cfg = Config {
            device: if gpu { Device::CUDA } else { Device::CPU },
            compute_type: if gpu {
                ComputeType::INT8_FLOAT16
            } else {
                ComputeType::INT8
            },
            num_threads_per_replica: threads as usize,
            ..Default::default()
        };
        Model::new(dir, cfg)
    }
    pub fn load(dir: &Path, threads: i32, cfg: &Speech) -> Result<Self> {
        let auto = cfg.local_device == "auto";
        let mut gpu =
            cfg.local_device == "gpu" || auto && ct2rs_sys::get_device_count(Device::CUDA) > 0;
        let model = Self::model(dir, threads, gpu).or_else(|e| {
            if auto && gpu {
                gpu = false;
                Self::model(dir, threads, false)
            } else {
                Err(e)
            }
        })?;
        let bands = model.n_mels();
        ensure!(
            matches!(bands, 80 | 128),
            "Unsupported Whisper mel dimensions."
        );
        let tokenizer = Tokenizer::from_file(dir.join("tokenizer.json"))
            .map_err(|_| anyhow::anyhow!("Could not load Whisper vocabulary."))?;
        let mut prompt = Vec::new();
        if !cfg.vocabulary.trim().is_empty() {
            let encoding = tokenizer
                .encode(format!(" {}", cfg.vocabulary.trim()), false)
                .map_err(|_| anyhow::anyhow!("Could not encode the vocabulary."))?;
            let tokens = encoding.get_tokens();
            prompt.extend(
                tokens[tokens.len().saturating_sub(223)..]
                    .iter()
                    .filter(|s| !s.starts_with("<|"))
                    .cloned(),
            );
        }
        Ok(Self {
            model,
            timestamp: first_timestamp(dir, &tokenizer)?,
            tokenizer,
            mel: Mel::new(bands)?,
            dir: dir.into(),
            threads,
            auto,
            gpu,
            prompt,
        })
    }
    pub fn device(&self) -> &str {
        if self.gpu { "cuda" } else { "cpu" }
    }
    pub fn decode(
        &mut self,
        samples: &[f32],
        language: &str,
        stop: &AtomicBool,
    ) -> Result<Transcript> {
        let features = self.mel.features(samples);
        if features.frames == 0 {
            return Ok(Transcript::default());
        }
        match self.transcribe(&features, language, samples.len(), stop) {
            Err(_) if self.gpu && self.auto && !stop.load(Ordering::Relaxed) => {
                self.model = Self::model(&self.dir, self.threads, false)?;
                self.gpu = false;
                self.transcribe(&features, language, samples.len(), stop)
            }
            result => result,
        }
    }

    fn text(&self, ids: &[u32], eot: u32) -> Result<String> {
        let lexical = ids
            .iter()
            .copied()
            .filter(|&id| id < eot)
            .collect::<Vec<_>>();
        self.tokenizer
            .decode(&lexical, true)
            .map(|s| s.trim().to_owned())
            .map_err(|_| anyhow::anyhow!("Invalid Whisper output."))
    }

    fn generate(
        &self,
        encoded: &StorageView<'_>,
        prompts: &[Vec<String>],
        eot: u32,
        retry: bool,
        stop: &AtomicBool,
    ) -> Result<Hypothesis> {
        let mut best: Option<Hypothesis> = None;
        // Use beam search first. Sample five hypotheses only for difficult
        // clips, matching the existing confidence and compression fallback.
        let temperatures = [0., 0.2, 0.4, 0.6, 0.8, 1.];
        for &temperature in &temperatures[if retry { 2 } else { 0 }..] {
            require_active(stop)?;
            let mut options = WhisperOptions {
                return_no_speech_prob: true,
                return_scores: true,
                no_repeat_ngram_size: if retry { 4 } else { 0 },
                ..Default::default()
            };
            if temperature > 0. {
                options.sampling_temperature = temperature;
                options.sampling_topk = 0;
                options.beam_size = 1;
                options.num_hypotheses = 5;
            }
            let result = self
                .model
                .generate(encoded, prompts, &options)?
                .into_iter()
                .next()
                .context("No transcription returned.")?;
            let ids = result
                .sequences_ids
                .first()
                .context("No token sequence.")?
                .iter()
                .map(|&v| u32::try_from(v))
                .collect::<Result<Vec<_>, _>>()?;
            let score = *result.scores.first().context("Missing Whisper score.")?;
            let n = ids.len() as f32;
            let candidate = Hypothesis {
                log_probability: score * n / (n + 1.),
                no_speech: result.no_speech_prob,
                repetitive: compressed_repetition(&self.text(&ids, eot)?)?,
                ids,
                temperature,
            };
            if !candidate.retry() {
                return Ok(candidate);
            }
            if best
                .as_ref()
                .is_none_or(|previous| candidate.better_than(previous))
            {
                best = Some(candidate);
            }
        }
        let mut best = best.context("No Whisper hypotheses.")?;
        // Once every retry is exhausted, reset context for the next segment.
        best.temperature = 1.;
        Ok(best)
    }

    fn transcribe(
        &self,
        features: &Features,
        language: &str,
        samples: usize,
        stop: &AtomicBool,
    ) -> Result<Transcript> {
        require_active(stop)?;
        let shape = [1, self.mel.filters.len(), FRAMES];
        let mut task = vec!["<|startoftranscript|>".to_owned()];
        let mut lang = "en".to_owned();
        if self.model.is_multilingual() {
            let token = if language.is_empty() {
                // The language pass includes the final analysis frame, while
                // the transcript pass uses only complete frames.
                let mut data = features.window(0, true);
                let input = StorageView::new(&shape, &mut data, Device::CPU)?;
                self.model
                    .detect_language(&input)?
                    .into_iter()
                    .flatten()
                    .next()
                    .context("Missing language prediction.")?
                    .language
            } else {
                format!("<|{language}|>")
            };
            lang = token.trim_start_matches("<|").trim_end_matches("|>").into();
            task.extend([token, "<|transcribe|>".into()]);
        }
        let timestamp = self.timestamp;
        let eot = self
            .tokenizer
            .token_to_id("<|endoftext|>")
            .context("Missing end token.")?;

        for retry in [false, true] {
            let mut previous = self.prompt.clone();
            let mut seek = 0;
            let mut text = Vec::new();
            let mut voiced = false;
            while seek < features.frames {
                require_active(stop)?;
                let mut data = features.window(seek, false);
                let input = StorageView::new(&shape, &mut data, Device::CPU)?;
                let encoded = self.model.encode(&input, false)?;
                let mut prompt = Vec::new();
                if !previous.is_empty() {
                    prompt.push("<|startofprev|>".into());
                    prompt.extend_from_slice(&previous[previous.len().saturating_sub(223)..]);
                }
                prompt.extend_from_slice(&task);
                let candidate = self.generate(&encoded, &[prompt], eot, retry, stop)?;
                let frames = (features.frames - seek).min(FRAMES);
                if candidate.silent() {
                    seek += frames;
                    continue;
                }
                let (parts, advance) = segments(&candidate.ids, timestamp, frames);
                ensure!(advance > 0, "Whisper returned a non-advancing timestamp.");
                seek += advance;
                for span in parts {
                    if span.len() > 1 && span[0] >= timestamp && span.first() == span.last() {
                        continue;
                    }
                    let segment = self.text(span, eot)?;
                    if segment.is_empty() {
                        continue;
                    }
                    voiced |= candidate.no_speech <= 0.85;
                    text.push(segment);
                    if seek < features.frames {
                        previous
                            .extend(span.iter().filter_map(|&id| self.tokenizer.id_to_token(id)));
                    }
                }
                if retry || candidate.temperature > 0.5 {
                    previous.clear();
                }
            }
            let text = if voiced {
                text.join(" ")
            } else {
                String::new()
            };
            if !looping(&text, samples) {
                return Ok(Transcript {
                    text,
                    language: lang,
                    ..Default::default()
                });
            }
        }
        anyhow::bail!("Decoder repeated a phrase.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_timestamp_requires_matching_decoder_vocabulary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut tokenizer = Tokenizer::new(tokenizers::models::bpe::BPE::default());
        tokenizer
            .add_special_tokens([tokenizers::AddedToken::from("<|notimestamps|>", true)])
            .unwrap();
        let path = dir.path().join("vocabulary.txt");
        std::fs::write(&path, "<|notimestamps|>\n<|0.00|>\n")?;
        assert_eq!(first_timestamp(dir.path(), &tokenizer)?, 1);
        std::fs::write(path, "<|notimestamps|>\nwrong\n")?;
        assert!(first_timestamp(dir.path(), &tokenizer).is_err());
        Ok(())
    }

    #[test]
    fn pad_after_normalization_and_keep_the_whole_encoder_window() {
        // Reference values computed with the locked faster-whisper extractor.
        // This covers both edges, a partial final hop and a loud last sample.
        let mut sample = vec![0.0; 16_037];
        sample[0] = 0.5;
        sample[1] = 0.25;
        sample[777] = -0.75;
        sample[16_036] = 1.0;
        for (bands, expected) in [
            (80, [0.5988665, 0.528319, -0.9036046, -1.3990302, 0.5815644]),
            (
                128,
                [0.5231073, 0.5553671, -0.9059259, -1.3456769, 0.5816109],
            ),
        ] {
            let features = Mel::new(bands).unwrap().features(&sample);
            assert_eq!(features.frames, 100);
            let speech = features.window(0, false);
            let detection = features.window(0, true);
            assert_eq!(speech.len(), bands * 3000);
            for row in speech.as_chunks::<FRAMES>().0.iter() {
                assert!(row[100..].iter().all(|v| *v == 0.));
            }
            for (i, value) in [
                0,
                42 * FRAMES + 5,
                56 * FRAMES + 99,
                32 * FRAMES + 98,
                (bands - 1) * FRAMES + 100,
            ]
            .into_iter()
            .zip(expected)
            {
                assert!(
                    (detection[i] - value).abs() < 0.0001,
                    "band count {bands}, index {i}, actual {}",
                    detection[i]
                );
            }
            assert_eq!(features.window(80, false)[0..20], speech[80..100]);
        }
    }

    #[test]
    fn timestamp_tail_restarts_after_last_finished_phrase_only() {
        let ids = [100, 1, 2, 150, 150, 3, 4, 5];
        let (parts, next) = segments(&ids, 100, 500);
        assert_eq!(parts, [&ids[..4]]);
        assert_eq!(next, 100);
        let done = [100, 1, 2, 150, 150, 3, 4, 230];
        let (parts, next) = segments(&done, 100, 500);
        assert_eq!(parts, [&done[..4], &done[4..]]);
        assert_eq!(next, 500);
        assert_eq!(segments(&[100, 1, 2], 100, 30).1, 30);
        assert_eq!(segments(&[100, 1, 100, 100], 100, 30).1, 0);
    }

    #[test]
    fn confidence_fallback_respects_silence_and_repeated_predictions() {
        let mut h = Hypothesis {
            ids: vec![],
            log_probability: -1.1,
            no_speech: 0.1,
            repetitive: false,
            temperature: 0.,
        };
        assert!(h.retry());
        h.no_speech = 0.7;
        assert!(h.silent());
        assert!(!h.retry());
        h.log_probability = -0.4;
        assert!(!h.silent());
        assert!(!h.retry());
        h.repetitive = compressed_repetition(&"the same repeated words ".repeat(10)).unwrap();
        assert!(h.retry());
        assert!(!compressed_repetition("Try an ordinary short sentence.").unwrap());
    }

    #[test]
    fn preserve_quiet_bins_alongside_loud_harmonics() {
        // Deterministic sawtooth, identical to a PCM16 input. Reference
        // values from the locked 128-band faster-whisper extractor.
        let samples: Vec<_> = (0..8321).map(|i| ((i % 37) as f32 - 18.) / 32.).collect();
        let m = Mel::new(128).unwrap().features(&samples);
        for (band, frame, expected) in [
            (8, 6, -0.15252721),
            (32, 32, 0.3531825),
            (49, 16, 0.34949136),
            (64, 12, 1.0466366),
            (96, 30, -0.2542776),
            (106, 17, 0.76247954),
            (117, 1, 0.67541426),
            (127, 33, 0.7054248),
            (127, 52, 0.6076854),
        ] {
            let value = m.data[band * (m.frames + 1) + frame];
            assert!(
                (value - expected).abs() < 5e-7,
                "band {band} frame {frame}: {value}"
            );
        }
    }

    #[test]
    fn mel_silence_and_tone_have_expected_shape() {
        // The vector logarithm of the 1e-10 power floor rounds one ULP
        // below -10. Padding after normalization is still exactly zero.
        let silence = -1.5;
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let silence = if log10::use_svml() {
            -1.5000002
        } else {
            silence
        };
        for bands in [80, 128] {
            let mel = Mel::new(bands).unwrap();
            let data = mel.features(&[0.; 1600]).window(0, false);
            assert_eq!(data.len(), 3000 * bands);
            assert!(
                data.as_chunks::<FRAMES>()
                    .0
                    .iter()
                    .all(|row| row[..10].iter().all(|x| *x == silence)
                        && row[10..].iter().all(|x| *x == 0.))
            );
            let tone: Vec<_> = (0..16000)
                .map(|i| (std::f32::consts::TAU * 440. * i as f32 / 16000.).sin())
                .collect();
            let data = mel.features(&tone).window(0, false);
            assert!(data.iter().all(|x| x.is_finite()));
            let peak = (0..bands)
                .max_by(|a, b| data[a * FRAMES + 5].total_cmp(&data[b * FRAMES + 5]))
                .unwrap();
            assert!(mel.filters[peak][11] > 0.);
        }
    }
}
