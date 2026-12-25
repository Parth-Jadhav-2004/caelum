//! CPAL capture always stays in memory. Normalize the device's native rate
//! and channel count before applying the same 20 ms level and silence checks.
use crate::config::{App, Microphone};
use anyhow::{Context, Result, bail, ensure};
use cpal::{
    Device, SampleFormat, SampleRate, Stream, StreamConfig, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    io::Cursor,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(target_os = "linux")]
mod pulse;

pub const RATE: usize = 16_000;
const BLOCK: usize = RATE / 50;
pub const SPEECH: usize = RATE * 80 / 1000;

pub fn wav(pcm: &[i16]) -> Vec<u8> {
    let mut data = Vec::with_capacity(44 + 2 * pcm.len());
    {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE as u32,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer =
            hound::WavWriter::new(Cursor::new(&mut data), spec).expect("in-memory WAV header");
        // Hound reuses its scratch buffer across flushes. Bound it to 32 KiB
        // even when a whole recording is sent in a single Cloud request.
        for samples in pcm.chunks(16 * 1024) {
            let mut body = writer.get_i16_writer(samples.len() as u32);
            for &s in samples {
                body.write_sample(s);
            }
            body.flush().expect("in-memory WAV samples");
        }
        writer.finalize().expect("in-memory WAV finalization");
    }
    data
}
pub fn fixture(path: &std::path::Path) -> Result<Vec<i16>> {
    let reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    ensure!(
        spec.channels == 1
            && spec.sample_rate == RATE as u32
            && spec.bits_per_sample == 16
            && spec.sample_format == hound::SampleFormat::Int,
        "Choose a mono 16 kHz 16-bit PCM WAV."
    );
    ensure!(
        reader.duration() as usize <= RATE * 600,
        "Recording exceeds 10 minutes."
    );
    Ok(reader.into_samples().collect::<Result<Vec<i16>, _>>()?)
}

pub struct InputDevice {
    pub id: String,
    pub label: String,
}
pub fn devices() -> Result<Vec<InputDevice>> {
    #[cfg(target_os = "linux")]
    if let Some(devices) = pulse::devices() {
        return Ok(devices);
    }
    Ok(cpal::default_host()
        .input_devices()?
        .filter_map(|d| d.name().ok())
        .map(|id| InputDevice {
            label: id.clone(),
            id,
        })
        .collect())
}
/// Inspect advertised formats without recording. All supported input rates
/// are converted to mono PCM16. Report a direct path separately to doctor.
pub fn check_device(input: &Option<Microphone>) -> Result<bool> {
    #[cfg(target_os = "linux")]
    if pulse::resolve(input.as_ref())?.is_some() {
        return Ok(true);
    }
    let mic = device(input)?;
    let cfg = mic.default_input_config()?;
    ensure!(
        cfg.channels() > 0 && cfg.sample_rate().0 > 0,
        "Invalid microphone format."
    );
    let direct = input_format(&cfg) == DICTATION_FORMAT
        || mic.supported_input_configs().is_ok_and(|mut modes| {
            modes.any(|mode| {
                mode.try_with_sample_rate(SampleRate(RATE as u32))
                    .is_some_and(|m| input_format(&m) == DICTATION_FORMAT)
            })
        });
    ensure!(
        direct
            || matches!(
                cfg.sample_format(),
                SampleFormat::I8
                    | SampleFormat::U8
                    | SampleFormat::I16
                    | SampleFormat::U16
                    | SampleFormat::I32
                    | SampleFormat::U32
                    | SampleFormat::F32
                    | SampleFormat::F64
            ),
        "This microphone sample format is unsupported."
    );
    Ok(direct)
}
fn device(input: &Option<Microphone>) -> Result<Device> {
    let host = cpal::default_host();
    match input {
        Some(Microphone::Name(name)) if !name.is_empty() => {
            let available = host.input_devices()?.collect::<Vec<_>>();
            let exact = available
                .iter()
                .position(|d| d.name().is_ok_and(|n| n == *name));
            let mut partial = available.iter().enumerate().filter(|(_, d)| {
                d.name()
                    .is_ok_and(|n| n.to_lowercase().contains(&name.to_lowercase()))
            });
            let index = exact.or_else(|| {
                let (i, _) = partial.next()?;
                partial.next().is_none().then_some(i)
            });
            index.and_then(|i| available.into_iter().nth(i))
        }
        // Windows v0.5.8 stored a PortAudio index across host APIs and outputs.
        // The same ordinal in CPAL's input list can select a different microphone.
        #[cfg(windows)]
        Some(Microphone::Id(_)) => bail!("Reselect your microphone in Settings after upgrading."),
        #[cfg(not(windows))]
        Some(Microphone::Id(id)) => host.input_devices()?.nth(usize::try_from(*id)?),
        _ => host.default_input_device(),
    }
    .context("The selected microphone is unavailable. Choose a different input.")
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Level {
    pub samples: usize,
    pub speech: usize,
    pub bars: [f32; 17],
    pub speaking: bool,
    pub full: bool,
}
impl Level {
    pub fn has_meter_reading(&self) -> bool {
        self.samples >= BLOCK
    }

    pub fn audible(self) -> bool {
        self.speech >= SPEECH
    }
    pub fn duration_ms(self) -> usize {
        self.samples * 1000 / RATE
    }
}

struct Buffer {
    pcm: Vec<i16>,
    capacity: usize,
    level: Level,
    silence: f32,
    above: usize,
    below: usize,
    source_rate: u32,
    phase: u32,
    integral: f32,
}
impl Buffer {
    fn new(source_rate: u32, seconds: u32, silence_dbfs: f64) -> Self {
        let capacity = RATE * seconds as usize;
        Self {
            pcm: Vec::with_capacity(capacity),
            capacity,
            level: Level::default(),
            silence: silence_dbfs as f32,
            above: 0,
            below: 0,
            source_rate,
            phase: 0,
            integral: 0.,
        }
    }
    // Preserve the incoming PCM exactly on a mono 16 kHz source. Device
    // callbacks need not align to the 20 ms level meter boundaries.
    fn append_pcm(&mut self, mut input: &[i16]) {
        debug_assert_eq!(self.source_rate, RATE as u32);
        while !input.is_empty() && !self.level.full {
            let next = (BLOCK - self.pcm.len() % BLOCK)
                .min(self.capacity - self.pcm.len())
                .min(input.len());
            self.pcm.extend_from_slice(&input[..next]);
            input = &input[next..];
            self.level.samples = self.pcm.len();
            self.level.full = self.pcm.len() >= self.capacity;
            if self.pcm.len().is_multiple_of(BLOCK) {
                self.meter();
            }
        }
    }

    // Integrate each input frame over the exact fraction of its destination
    // sample. Carry phase across callbacks to avoid drift at 44.1 kHz.
    fn push(&mut self, value: f32) {
        let mut remaining = RATE as u32;
        while remaining > 0 && !self.level.full {
            let span = remaining.min(self.source_rate - self.phase);
            self.integral += span as f32 * value;
            self.phase += span;
            remaining -= span;
            if self.phase == self.source_rate {
                let sample = (self.integral / self.source_rate as f32 * 32768.).round() as i16;
                self.pcm.push(sample);
                self.phase = 0;
                self.integral = 0.;
                self.level.samples = self.pcm.len();
                self.level.full = self.pcm.len() >= self.capacity;
                if self.pcm.len().is_multiple_of(BLOCK) {
                    self.meter();
                }
            }
        }
    }
    fn meter(&mut self) {
        let samples = &self.pcm[self.pcm.len() - BLOCK..];
        let power = samples
            .iter()
            .map(|&x| (x as f32 / 32768.).powi(2))
            .sum::<f32>()
            / BLOCK as f32;
        let db = 10. * power.max(1e-18).log10();
        let energy = ((db + 55.) / 43.).clamp(0., 1.);
        let old = self.level.bars[16];
        let gain = 1. - (-0.02_f32 / if energy > old { 0.04 } else { 0.18 }).exp();
        self.level.bars.rotate_left(1);
        self.level.bars[16] = old + gain * (energy - old);
        if db > self.silence {
            self.level.speech += BLOCK;
            self.above += BLOCK;
            self.below = 0;
            if self.above >= SPEECH {
                self.level.speaking = true;
            }
        } else {
            self.above = 0;
            self.below += BLOCK;
            if self.below >= RATE / 4 {
                self.level.speaking = false;
            }
        }
    }
}

enum Source {
    Device {
        _stream: Stream,
    },
    #[cfg(target_os = "linux")]
    Pulse {
        _stream: pulse::PulseStream,
    },
    Replay(std::time::Instant, Vec<i16>),
}
fn input_format(mode: &SupportedStreamConfig) -> (SampleRate, u16, SampleFormat) {
    (mode.sample_rate(), mode.channels(), mode.sample_format())
}

const DICTATION_FORMAT: (SampleRate, u16, SampleFormat) =
    (SampleRate(RATE as u32), 1, SampleFormat::I16);

// WASAPI validates the format before opening a stream. Avoid enumerating
// every supported sample rate on a hotkey press or retrying the same format.
#[cfg(any(windows, test))]
fn wasapi_candidates(
    default: &SupportedStreamConfig,
) -> impl Iterator<Item = SupportedStreamConfig> {
    let native = input_format(default);
    let same_layout = (DICTATION_FORMAT.0, native.1, native.2);
    let buffer = *default.buffer_size();
    [
        Some(DICTATION_FORMAT),
        (same_layout != DICTATION_FORMAT).then_some(same_layout),
    ]
    .into_iter()
    .flatten()
    .filter(move |format| *format != native)
    .map(move |(rate, channels, format)| SupportedStreamConfig::new(channels, rate, buffer, format))
}

pub struct Capture {
    source: Source,
    buffer: Arc<Mutex<Buffer>>,
    interrupted: Arc<AtomicBool>,
}
impl Capture {
    /// A clocked test input uses the same metering, duration, chunking and
    /// cancellation code as a microphone without opening a recording device.
    pub fn replay(path: &std::path::Path, cfg: &App, limit: u32) -> Result<Self> {
        let frames = fixture(path)?;
        ensure!(!frames.is_empty(), "Choose a nonempty WAV.");
        Ok(Self {
            source: Source::Replay(std::time::Instant::now(), frames),
            buffer: Arc::new(Mutex::new(Buffer::new(
                RATE as u32,
                limit,
                cfg.silence_dbfs,
            ))),
            interrupted: Arc::new(AtomicBool::new(false)),
        })
    }
    pub fn start(cfg: &App, limit: u32) -> Result<Self> {
        let limit = limit.min(cfg.max_recording_seconds);
        #[cfg(target_os = "linux")]
        if let Some(name) = pulse::resolve(cfg.microphone.as_ref())? {
            let interrupted = Arc::new(AtomicBool::new(false));
            let buffer = Arc::new(Mutex::new(Buffer::new(
                RATE as u32,
                limit,
                cfg.silence_dbfs,
            )));
            let stream = pulse::PulseStream::start(name, buffer.clone(), interrupted.clone())?;
            return Ok(Self {
                source: Source::Pulse { _stream: stream },
                buffer,
                interrupted,
            });
        }
        let mic = device(&cfg.microphone)?;
        let default = mic
            .default_input_config()
            .context("No supported microphone format.")?;
        // A 16 kHz device can still default to stereo or floating point.
        // Prefer the original capture format, then fall back to the working
        // native mode if the device cannot open any 16 kHz alternative.
        if input_format(&default) != DICTATION_FORMAT {
            #[cfg(windows)]
            let preferred = wasapi_candidates(&default);
            #[cfg(not(windows))]
            let preferred = mic
                .supported_input_configs()
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|mode| mode.try_with_sample_rate(SampleRate(RATE as u32)))
                .min_by_key(|mode| {
                    (
                        mode.channels() != 1,
                        mode.sample_format() != SampleFormat::I16,
                        mode.channels(),
                    )
                })
                .filter(|mode| input_format(mode) != input_format(&default))
                .into_iter();
            for mode in preferred {
                if let Ok(capture) = Self::open(&mic, &mode, limit, cfg.silence_dbfs) {
                    return Ok(capture);
                }
            }
        }
        Self::open(&mic, &default, limit, cfg.silence_dbfs)
    }
    fn open(
        mic: &Device,
        mode: &SupportedStreamConfig,
        limit: u32,
        silence_dbfs: f64,
    ) -> Result<Self> {
        let interrupted = Arc::new(AtomicBool::new(false));
        let settings = mode.config();
        ensure!(
            settings.channels != 0 && settings.sample_rate.0 > 0,
            "Invalid microphone format."
        );
        let buffer = Arc::new(Mutex::new(Buffer::new(
            settings.sample_rate.0,
            limit,
            silence_dbfs,
        )));
        macro_rules! input {
            ($t:ty) => {
                build::<$t>(mic, &settings, buffer.clone(), interrupted.clone())?
            };
        }
        let stream = match mode.sample_format() {
            SampleFormat::I16
                if settings.channels == 1 && settings.sample_rate.0 == RATE as u32 =>
            {
                let sink = buffer.clone();
                let failed = interrupted.clone();
                mic.build_input_stream(
                    &settings,
                    move |data: &[i16], _| sink.lock().unwrap().append_pcm(data),
                    move |_| failed.store(true, Ordering::Release),
                    None,
                )?
            }
            SampleFormat::F32 => input!(f32),
            SampleFormat::F64 => input!(f64),
            SampleFormat::I16 => input!(i16),
            SampleFormat::U16 => input!(u16),
            SampleFormat::I32 => input!(i32),
            SampleFormat::U32 => input!(u32),
            SampleFormat::I8 => input!(i8),
            SampleFormat::U8 => input!(u8),
            _ => bail!("This microphone sample format is unsupported."),
        };
        stream.play().context("Could not start the microphone.")?;
        Ok(Self {
            source: Source::Device { _stream: stream },
            buffer,
            interrupted,
        })
    }
    pub fn level(&self) -> Result<Level> {
        ensure!(
            !self.interrupted.load(Ordering::Acquire),
            "Microphone disconnected. Recording discarded."
        );
        let mut b = self.buffer.lock().unwrap();
        if let Source::Replay(start, frames) = &self.source {
            let end = ((start.elapsed().as_secs_f64() * RATE as f64) as usize)
                .min(frames.len())
                .min(b.capacity);
            let start = b.pcm.len();
            b.append_pcm(&frames[start..end]);
            b.level.full |= end == frames.len();
        }
        Ok(b.level)
    }
    pub fn chunk(&self, start: usize, end: usize) -> Vec<i16> {
        self.buffer.lock().unwrap().pcm[start..end].to_owned()
    }
    pub fn finish(self) -> Result<(Vec<i16>, Level)> {
        if matches!(self.source, Source::Replay(..)) {
            self.level()?;
        }
        drop(self.source);
        ensure!(
            !self.interrupted.load(Ordering::Acquire),
            "Capture interrupted. Recording discarded."
        );
        let mut b = self.buffer.lock().unwrap();
        Ok((std::mem::take(&mut b.pcm), b.level))
    }
}
fn build<T: cpal::SizedSample>(
    device: &Device,
    settings: &StreamConfig,
    buffer: Arc<Mutex<Buffer>>,
    failed: Arc<AtomicBool>,
) -> Result<Stream>
where
    f32: cpal::FromSample<T>,
{
    let channels = settings.channels as usize;
    Ok(device.build_input_stream(
        settings,
        move |data: &[T], _| {
            let mut b = buffer.lock().unwrap();
            for frame in data.chunks_exact(channels) {
                if b.level.full {
                    break;
                }
                b.push(frame.iter().map(|x| x.to_sample::<f32>()).sum::<f32>() / channels as f32);
            }
        },
        move |_| failed.store(true, Ordering::Release),
        None,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn legacy_portaudio_indices_require_reselection() {
        for id in [0, 1, 42] {
            let err = check_device(&Some(Microphone::Id(id))).unwrap_err();
            assert!(err.to_string().contains("Reselect your microphone"));
        }
    }

    #[test]
    fn prefer_mono_pcm_without_retrying_the_default() {
        use SampleFormat::{F32, I16};
        for (rate, channels, format, expected) in [
            (16_000, 1, I16, vec![]),
            (16_000, 2, I16, vec![DICTATION_FORMAT]),
            (16_000, 1, F32, vec![DICTATION_FORMAT]),
            (16_000, 2, F32, vec![DICTATION_FORMAT]),
            (44_100, 1, I16, vec![DICTATION_FORMAT]),
            (
                48_000,
                2,
                F32,
                vec![DICTATION_FORMAT, (SampleRate(16_000), 2, F32)],
            ),
        ] {
            let default = SupportedStreamConfig::new(
                channels,
                SampleRate(rate),
                cpal::SupportedBufferSize::Unknown,
                format,
            );
            let candidates = wasapi_candidates(&default)
                .map(|mode| input_format(&mode))
                .collect::<Vec<_>>();
            assert_eq!(candidates, expected);
            assert!(!candidates.contains(&input_format(&default)));
        }
    }
    #[test]
    fn bounds_speech_and_silence_at_native_sample_rates() {
        for rate in [8000, 16000, 44100, 48000, 96000] {
            let mut b = Buffer::new(rate, 1, -60.);
            for _ in 0..rate / 2 {
                b.push(0.)
            }
            assert!(!b.level.audible());
            for _ in 0..rate * 6 / 100 {
                b.push(0.5)
            }
            assert!(!b.level.audible());
            for _ in 0..rate * 2 / 100 {
                b.push(0.5)
            }
            assert!(b.level.audible() && b.level.speaking);
            assert!(b.level.bars[16] > 0.);
            for _ in 0..rate {
                b.push(0.)
            }
            assert!(!b.level.speaking && b.level.full);
            assert_eq!(b.pcm.len(), RATE);
        }
    }
    #[test]
    fn direct_pcm_preserves_edges_across_fragmented_callbacks() {
        let samples = (0..RATE + 576)
            .map(|i| (i as i16).wrapping_mul(317))
            .collect::<Vec<_>>();
        let mut direct = Buffer::new(RATE as u32, 1, -56.);
        let mut converted = Buffer::new(RATE as u32, 1, -56.);
        for packet in samples.chunks(199) {
            direct.append_pcm(packet);
            for &v in packet {
                converted.push(f32::from(v) / 32768.);
            }
        }
        assert!(direct.level.full);
        assert_eq!(direct.pcm, samples[..RATE]);
        assert_eq!(direct.pcm, converted.pcm);
        assert_eq!(direct.level.speech, converted.level.speech);
        assert_eq!(direct.level.bars, converted.level.bars);
    }
    #[test]
    fn replay_rejects_wrong_format_and_truncated_wav() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("fixture.wav");
        for (channels, sample_rate, bits_per_sample) in
            [(2, 16000, 16), (1, 44100, 16), (1, 16000, 8)]
        {
            let mut writer = hound::WavWriter::create(
                &path,
                hound::WavSpec {
                    channels,
                    sample_rate,
                    bits_per_sample,
                    sample_format: hound::SampleFormat::Int,
                },
            )?;
            for _ in 0..channels {
                writer.write_sample(1i16)?;
            }
            writer.finalize()?;
            assert!(fixture(&path).is_err());
        }
        let mut data = wav(&[1, 2, 3]);
        data.pop();
        std::fs::write(&path, data)?;
        assert!(fixture(&path).is_err());
        Ok(())
    }

    #[test]
    fn wav_preserves_bytes_across_buffer_boundaries() {
        let samples = (0..32_769)
            .map(|i| (i as i16).wrapping_mul(317))
            .collect::<Vec<_>>();
        for len in [0, 16_383, 16_384, 16_385, 32_768, 32_769] {
            let data = wav(&samples[..len]);
            assert_eq!(data.len(), 44 + 2 * len);
            assert_eq!(&data[40..44], &((2 * len) as u32).to_le_bytes());
            for (bytes, sample) in data[44..].as_chunks::<2>().0.iter().zip(&samples) {
                assert_eq!(*bytes, sample.to_le_bytes());
            }
        }
    }

    #[test]
    fn wav_is_lossless_mono_pcm() {
        let pcm = [0, -1, 1, i16::MAX, i16::MIN];
        let wav = wav(&pcm);
        let r = hound::WavReader::new(Cursor::new(wav)).unwrap();
        assert_eq!(r.spec().channels, 1);
        assert_eq!(r.spec().sample_rate, 16_000);
        assert_eq!(
            r.into_samples::<i16>()
                .collect::<Result<Vec<_>, _>>()
                .unwrap(),
            pcm
        );
    }
}
