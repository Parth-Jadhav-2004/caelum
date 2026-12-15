//! PipeWire's PulseAudio server exposes stable source names and can perform
//! headset rate conversion. Keep ALSA for machines without a running server.
use super::{BLOCK, Buffer, InputDevice, Microphone};
use crate::platform::{installed, run_command};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use smol::{
    future,
    io::AsyncReadExt,
    process::{Child, Command, Stdio},
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Source {
    name: String,
    description: String,
    #[serde(default)]
    properties: serde_json::Value,
}
impl Source {
    fn is_input(&self) -> bool {
        !self.name.is_empty()
            && !self.name.ends_with(".monitor")
            && self.properties["device.class"] != "monitor"
    }
    fn built_in(&self) -> bool {
        self.name.starts_with("alsa_input.")
            && (self.properties["device.form_factor"] == "internal"
                || matches!(
                    self.properties["device.bus"].as_str(),
                    Some("pci" | "platform")
                ))
    }
}

async fn sources() -> Option<Vec<Source>> {
    if !installed("pactl") || !installed("parec") {
        return None;
    }
    let response = run_command("pactl", &["--format=json", "list", "sources"], None)
        .await
        .ok()?;
    let mut list: Vec<Source> = serde_json::from_str(&response).ok()?;
    list.retain(Source::is_input);
    Some(list)
}
fn choices(list: &[Source]) -> Vec<InputDevice> {
    let mut counts = HashMap::new();
    for source in list {
        *counts.entry(&source.description).or_insert(0usize) += 1;
    }
    list.iter()
        .map(|s| InputDevice {
            id: format!("pulse:{}", s.name),
            label: if counts[&s.description] > 1 {
                format!("{} · {}", s.description, s.name)
            } else {
                s.description.clone()
            },
        })
        .collect()
}
pub(super) fn devices() -> Option<Vec<InputDevice>> {
    Some(choices(&smol::block_on(sources())?))
}

fn fallback<'a>(name: &str, list: &'a [Source]) -> Option<&'a Source> {
    if !name.starts_with("bluez_input.") || list.iter().any(|s| s.name == name) {
        return None;
    }
    list.iter().find(|s| s.built_in())
}
fn select(
    list: &[Source],
    selection: Option<&str>,
    default: Option<&str>,
) -> Result<Option<String>> {
    let Some(selection) = selection else {
        ensure!(!list.is_empty(), "No microphone is connected.");
        let name = default
            .context("Cannot read the default microphone. Choose a microphone in Settings.")?;
        ensure!(
            list.iter().any(|s| s.name == name),
            "The default source is not an available microphone. Choose an input in Settings."
        );
        return Ok(Some(name.to_owned()));
    };
    let stable = selection.strip_prefix("pulse:");
    let name = stable.unwrap_or(selection);
    if let Some(source) = list.iter().find(|s| s.name == name) {
        return Ok(Some(source.name.clone()));
    }
    if stable.is_some() {
        // A disconnected headset can fall back only to the computer's own
        // microphone. Do not change the stored name or choose another USB mic.
        if let Some(source) = fallback(name, list) {
            return Ok(Some(source.name.clone()));
        }
        bail!("The selected microphone is disconnected. Reconnect it or choose another input.");
    }
    let mut found = list.iter().filter(|s| s.description == name);
    let result = found.next().map(|s| s.name.clone());
    ensure!(
        found.next().is_none(),
        "Multiple microphones have this name. Select one again in Settings."
    );
    Ok(result)
}
pub(super) fn resolve(selection: Option<&Microphone>) -> Result<Option<String>> {
    let selection = match selection {
        Some(Microphone::Id(_)) => return Ok(None),
        Some(Microphone::Name(name)) if !name.is_empty() => Some(name.as_str()),
        _ => None,
    };
    smol::block_on(async {
        let Some(list) = sources().await else {
            ensure!(
                !selection.is_some_and(|s| s.starts_with("pulse:")),
                "Audio server unavailable. Reconnect the microphone and retry."
            );
            return Ok(None);
        };
        let default = if selection.is_none() {
            run_command("pactl", &["get-default-source"], None)
                .await
                .ok()
        } else {
            None
        };
        select(&list, selection, default.as_deref())
    })
}

fn open(source: &str) -> Result<Child> {
    Ok(Command::new("parec")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=16000",
            "--channels=1",
            "--latency-msec=20",
            "--client-name=Caelum",
            "--stream-name=Dictation",
            "--property=media.role=Communication",
        ])
        .arg(format!("--device={source}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?)
}
fn append(buffer: &mut Buffer, bytes: &[u8; BLOCK * 2]) {
    if buffer.level.full {
        return;
    }
    // Each frame is already mono and resampled to exactly 16 kHz.
    buffer.pcm.extend(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes),
    );
    buffer.level.samples = buffer.pcm.len();
    buffer.level.full = buffer.pcm.len() >= buffer.capacity;
    buffer.meter();
}

async fn record(
    mut name: String,
    buffer: Arc<Mutex<Buffer>>,
    ready: mpsc::Sender<()>,
    stopping: &async_channel::Receiver<()>,
    open: impl Fn(&str) -> Result<Child>,
    discover: impl AsyncFn() -> Option<Vec<Source>>,
) -> Result<()> {
    let mut ready = Some(ready);
    let mut stream = open(&name)?;
    let mut checked = Instant::now();
    let mut block = [0; BLOCK * 2];
    loop {
        let input = stream
            .stdout
            .as_mut()
            .context("No microphone input pipe.")?;
        let complete = future::or(
            async { input.read_exact(&mut block).await.is_ok() },
            async {
                smol::Timer::after(Duration::from_secs(2)).await;
                false
            },
        )
        .await;
        // Commit a complete frame from the old source before a periodic
        // device check. A switch discards only an incomplete final read.
        if complete {
            let full = {
                let mut b = buffer.lock().unwrap();
                append(&mut b, &block);
                b.level.full
            };
            if let Some(tx) = ready.take() {
                let _ = tx.send(());
            }
            if full {
                return Ok(());
            }
        }
        if name.starts_with("bluez_input.")
            && (!complete || checked.elapsed() >= Duration::from_secs(1))
        {
            checked = Instant::now();
            if let Some(list) = discover().await
                && let Some(source) = fallback(&name, &list)
            {
                drop(stream);
                if stopping.is_closed() {
                    return Ok(());
                }
                name = source.name.clone();
                stream = open(&name)?;
                // Never combine a partial frame from a disconnected device
                // with samples from the replacement microphone.
                continue;
            }
        }
        ensure!(
            complete,
            "Microphone disconnected or stopped sending audio."
        );
    }
}

pub(super) struct PulseStream {
    stop: async_channel::Sender<()>,
    task: Option<thread::JoinHandle<()>>,
}
impl PulseStream {
    pub(super) fn start(
        name: String,
        buffer: Arc<Mutex<Buffer>>,
        interrupted: Arc<AtomicBool>,
    ) -> Result<Self> {
        Self::start_with(name, buffer, interrupted, open)
    }
    fn start_with(
        name: String,
        buffer: Arc<Mutex<Buffer>>,
        interrupted: Arc<AtomicBool>,
        open: impl Fn(&str) -> Result<Child> + Send + 'static,
    ) -> Result<Self> {
        let (stop, rx) = async_channel::bounded(1);
        let (ready, first) = mpsc::channel();
        let task = thread::Builder::new()
            .name("caelum-audio".into())
            .spawn(move || {
                let result = smol::block_on(future::or(
                    async {
                        let _ = rx.recv().await;
                        Ok(())
                    },
                    record(name, buffer, ready, &rx, open, sources),
                ));
                if result.is_err() && !rx.is_closed() {
                    interrupted.store(true, Ordering::Release);
                }
            })?;
        let stream = Self {
            stop,
            task: Some(task),
        };
        first
            .recv_timeout(Duration::from_secs(4))
            .context("The microphone did not start. Check the headset profile.")?;
        Ok(stream)
    }
}
impl Drop for PulseStream {
    fn drop(&mut self) {
        self.stop.close();
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inputs() -> Vec<Source> {
        let mut list:Vec<Source>=serde_json::from_str(r#"[
            {"name":"output.monitor","description":"Loopback"},
            {"name":"something","description":"System output","properties":{"device.class":"monitor"}},
            {"name":"alsa_input.usb","description":"Sound","properties":{"device.bus":"usb"}},
            {"name":"alsa_input.builtin","description":"Sound","properties":{"device.bus":"pci"}},
            {"name":"bluez_input.headset","description":"Buds"}
        ]"#).unwrap();
        list.retain(Source::is_input);
        list
    }
    #[test]
    fn choices_exclude_monitors_and_disambiguate_duplicate_descriptions() {
        let list = inputs();
        let options = choices(&list);
        assert_eq!(options.len(), 3);
        assert_eq!(options[0].label, "Sound · alsa_input.usb");
        assert_eq!(options[2].id, "pulse:bluez_input.headset");
        assert!(select(&list, Some("Sound"), None).is_err());
        assert_eq!(
            select(&list, Some("Buds"), None).unwrap().as_deref(),
            Some("bluez_input.headset")
        );
        assert_eq!(
            select(&list, None, Some("alsa_input.usb"))
                .unwrap()
                .as_deref(),
            Some("alsa_input.usb")
        );
        assert!(select(&list, None, Some("output.monitor")).is_err());
        assert!(select(&list, None, None).is_err());
        assert!(
            select(&list, Some("Legacy ALSA name"), None)
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn only_a_disconnected_bluetooth_source_can_switch_to_builtin() {
        let list = inputs();
        let selection = Some("pulse:bluez_input.headset");
        assert!(fallback("bluez_input.headset", &list).is_none());
        assert!(select(&list[..1], selection, None).is_err());
        assert!(select(&list, Some("pulse:alsa_input.unplugged"), None).is_err());
        assert_eq!(
            select(&list[..2], selection, None).unwrap().as_deref(),
            Some("alsa_input.builtin")
        );
        assert_eq!(
            select(&list, selection, None).unwrap().as_deref(),
            Some("bluez_input.headset")
        );
    }
    fn synthetic(
        script: &'static str,
    ) -> (Result<PulseStream>, Arc<Mutex<Buffer>>, Arc<AtomicBool>) {
        let buffer = Arc::new(Mutex::new(Buffer::new(16_000, 1, -60.)));
        let error = Arc::new(AtomicBool::new(false));
        let stream = PulseStream::start_with(
            "test-input".into(),
            buffer.clone(),
            error.clone(),
            move |name| {
                assert_eq!(name, "test-input");
                Ok(Command::new("/bin/sh")
                    .args(["-c", script])
                    .stdout(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn()?)
            },
        );
        (stream, buffer, error)
    }
    #[test]
    fn partial_reads_are_joined_and_normal_stop_is_not_a_disconnect() {
        let (stream, b, failed) =
            synthetic("head -c 1 /dev/zero; head -c 639 /dev/zero; exec sleep 30");
        let stream = stream.unwrap();
        assert_eq!(b.lock().unwrap().pcm.len(), BLOCK);
        drop(stream);
        assert!(!failed.load(Ordering::Acquire));
    }
    #[test]
    fn a_closed_pipe_or_a_stall_cannot_pass_as_silence() {
        let (early, _, _) = synthetic("head -c 639 /dev/zero");
        assert!(early.is_err());
        let (stream, _, failed) = synthetic("head -c 640 /dev/zero; exec sleep 30");
        let stream = stream.unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !failed.load(Ordering::Acquire) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
        }
        assert!(failed.load(Ordering::Acquire));
        drop(stream);
    }
    #[test]
    fn bluetooth_switch_preserves_complete_frames_and_drops_partial_reads() {
        for (command, kept) in [
            // The source disappears just as the periodic check becomes due.
            ("sleep 1.1; head -c 640 /dev/zero", BLOCK),
            ("head -c 639 /dev/zero", 0),
        ] {
            let buffer = Arc::new(Mutex::new(Buffer::new(16_000, 1, -60.)));
            let (_tx, rx) = async_channel::bounded(1);
            let (ready, _first) = mpsc::channel();
            smol::block_on(record(
                "bluez_input.headset".into(),
                buffer.clone(),
                ready,
                &rx,
                |name| {
                    let script = match name {
                        "bluez_input.headset" => command,
                        "alsa_input.builtin" => "yes A | head -c 32000",
                        _ => panic!("Unexpected capture input"),
                    };
                    Ok(Command::new("/bin/sh")
                        .args(["-c", script])
                        .stdout(Stdio::piped())
                        .kill_on_drop(true)
                        .spawn()?)
                },
                async || Some(inputs().into_iter().take(2).collect()),
            ))
            .unwrap();
            let b = buffer.lock().unwrap();
            assert_eq!(b.pcm.len(), 16_000);
            assert!(b.pcm[..kept].iter().all(|&s| s == 0));
            assert!(
                b.pcm[kept..]
                    .iter()
                    .all(|&s| s == i16::from_le_bytes(*b"A\n"))
            );
        }
    }
    #[test]
    fn server_frames_have_the_same_meter_and_bounded_capture() {
        let mut b = Buffer::new(16_000, 1, -60.);
        let mut block = [0; 640];
        for chunk in block.as_chunks_mut::<2>().0 {
            chunk.copy_from_slice(&(-2000i16).to_le_bytes());
        }
        for _ in 0..3 {
            append(&mut b, &block)
        }
        assert!(!b.level.audible());
        append(&mut b, &block);
        assert!(b.level.audible());
        for _ in 0..60 {
            append(&mut b, &block)
        }
        assert!(b.level.full);
        assert_eq!(b.pcm.len(), 16000);
        assert!(b.pcm.iter().all(|s| *s == -2000));
    }
}
