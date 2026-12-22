use crate::{audio, credentials, models, online::Online, profile::Profile};
mod benchmark;
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::sync::atomic::AtomicBool;

pub fn handle(p: &Profile, args: &[String]) -> Result<bool> {
    let verb = args.first().map(String::as_str).unwrap_or("app");
    match verb {
        "app" | "serve" | "--background" => {
            ensure!(args.len() <= 1, "Unexpected desktop arguments.");
            return Ok(false);
        }
        "control" => {
            let action = args.get(1).context("Choose a control action.")?;
            ensure!(
                action == "status" || crate::platform::action(action).is_some(),
                "Unknown desktop command."
            );
            ensure!(
                args.len() == 2
                    || crate::platform::token_id(&args[2]).is_some()
                        && (args.len() == 3
                            && matches!(
                                action.as_str(),
                                "start" | "stop" | "cancel" | "press" | "release"
                            )
                            || cfg!(target_os = "linux")
                                && args.len() == 4
                                && matches!(action.as_str(), "start" | "press")
                                && !args[3].is_empty()
                                && !args[3].contains(char::is_whitespace)),
                "Unexpected command arguments."
            );
            let answer = crate::platform::request(p, &args[1..].join(" "))?;
            if action == "status" {
                let status: serde_json::Value = serde_json::from_str(&answer)
                    .context("The desktop service returned invalid status.")?;
                println!("{}", serde_json::to_string_pretty(&status)?);
            }
        }
        #[cfg(feature = "desktop")]
        "hud-demo" => {
            let seconds: f64 = option(args, "--seconds").unwrap_or("1.2").parse()?;
            ensure!(
                (0.1..=60.).contains(&seconds),
                "Choose a duration from 0.1 to 60 seconds."
            );
            crate::ui::demo(seconds);
        }
        verb if crate::platform::action(verb).is_some() => {
            ensure!(args.len() == 1, "Unexpected control arguments.");
            return Ok(false);
        }
        "-h" | "--help" => println!("Caelum {}\n{}", crate::updates::embedded_version(), HELP),
        "--version" => println!("Caelum {}", crate::updates::embedded_version()),
        "init" => {
            let path = &p.settings;
            let mut file =
                tempfile::NamedTempFile::new_in(path.parent().context("Invalid settings path.")?)?;
            std::io::Write::write_all(
                &mut file,
                toml::to_string_pretty(&crate::config::Config::default())?.as_bytes(),
            )?;
            file.as_file().sync_all()?;
            file.persist_noclobber(path)
                .context("Could not create settings. Existing files are never replaced.")?;
            println!("{}", path.display());
        }
        "devices" => {
            for (index, device) in audio::devices()?.into_iter().enumerate() {
                let id = if device.id.starts_with("pulse:") {
                    device.id
                } else {
                    index.to_string()
                };
                println!("{id}\t{}", device.label);
            }
        }
        "doctor" => doctor(p)?,
        "models" => {
            let action = args.get(1).context("Choose a model action.")?.as_str();
            ensure!(
                args.len()
                    == if matches!(action, "list" | "cleanup" | "stt") {
                        2
                    } else {
                        3
                    },
                "Incorrect number of model arguments."
            );
            match action {
                "list" => {
                    for m in models::catalog()
                        .iter()
                        .filter(|m| !m.retired() || m.installed(p, false))
                    {
                        println!(
                            "{}\t{}\t{:.0} MB\t{}",
                            m.id,
                            m.label,
                            m.download_bytes as f64 / 1e6,
                            if m.installed(p, false) {
                                "installed"
                            } else {
                                "not installed"
                            }
                        );
                    }
                }
                "cleanup" | "stt" => {
                    let cfg = p.load()?;
                    let provider = Online::new(p.clone())?;
                    let models = if action == "stt" {
                        provider.speech_models(&cfg.stt)?
                    } else {
                        provider.models(&cfg.cleanup.base_url, &cfg.cleanup.key_env)?
                    };
                    for name in models {
                        println!("{name}");
                    }
                }
                _ => {
                    let m = models::find(args.get(2).context("Choose a catalog model ID.")?)
                        .context("Unknown speech model.")?;
                    match action {
                        "download" => {
                            let mut last = 0;
                            m.download(p, &AtomicBool::new(false), |event| {
                                let percent = 100 * event.received / event.total.max(1);
                                if percent >= last + 5 || event.status != "Downloading" {
                                    eprintln!("{} {percent}%", event.status);
                                    last = percent;
                                }
                            })?;
                            println!("{} verified and installed", m.id);
                        }
                        "verify" => {
                            let report = m.verify(p)?;
                            println!("{}", serde_json::to_string_pretty(&report)?);
                            ensure!(report["ok"] == true, "Model verification failed.");
                        }
                        "pin" => println!("{}", serde_json::to_string_pretty(&m.pin()?)?),
                        "remove" => {
                            let installed = m.path(p).exists();
                            m.remove(p, &p.load()?.stt.local_model)?;
                            println!(
                                "{}",
                                json!({"freed_bytes":if installed{m.disk_bytes}else{0},"stored_in":p.data.join("models")})
                            );
                        }
                        _ => bail!("Unknown model action."),
                    }
                }
            }
        }
        #[cfg(feature = "local")]
        "install-nvidia" => {
            ensure!(args.len() == 1, "Unexpected install arguments.");
            models::nvidia::install(p)?;
            println!("NVIDIA runtime is ready. Choose Auto or GPU under Models.");
        }
        "benchmark" => benchmark::run(p, &args[1..])?,
        _ => bail!("Unknown command. See --help."),
    }
    Ok(true)
}
fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|a| a[0] == name)
        .map(|pair| pair[1].as_str())
}

const HELP: &str = r#"Usage: caelum [--profile DIR] [--config FILE] [command]

  app | --background | serve       Open the app or start in the background
  control open|settings|status|start|stop|toggle|cancel|retry|pause|resume|reload|shutdown
  control start TOKEN [ADDRESS]    Pair with control stop TOKEN or cancel TOKEN
                                    ADDRESS is the original Hyprland window
  devices | doctor | init          Inspect local settings or create defaults
  models list|stt|cleanup           List the catalog or online provider models
  models download|verify|remove ID Manage an offline model
  models pin ID                     Report hashes without installing weights
  install-nvidia                    Install optional CUDA 12 libraries (about 2.4 GB)
  hud-demo [--seconds N]            Show the recording level meter
  benchmark MANIFEST [--repeat N] [--output PATH]
     --engine local --model ID [--threads N] [--device auto|cpu|gpu] [--compare]
     --engine online --allow-upload [--single-only]
     Use - for a manifest on stdin. --compare requires baseline.raw and
     baseline.final for every clip. Differences return a nonzero status.

--profile isolates settings, secrets and history. Only isolated profiles accept
--input-wav FILE for a clocked mono 16 kHz replay without microphone or paste.
--config keeps profile data but isolates credentials and setup for that settings path."#;

fn doctor(p: &Profile) -> Result<()> {
    let cfg = p.load()?;
    let (total, available) = models::memory_mb();
    let mut checks = std::collections::BTreeMap::new();
    let devices = audio::devices().unwrap_or_default();
    let input = audio::check_device(&cfg.app.microphone);
    checks.insert("input_device", input.is_ok());
    checks.insert("microphone_16khz", input.is_ok());
    if cfg.stt.engine == "local" || cfg.stt.fallback == "local" {
        checks.insert(
            "local_models_supported",
            cfg!(feature = "local") && models::supported(),
        );
        let selected = models::find(&cfg.stt.local_model);
        checks.insert(
            "local_transcription_ready",
            selected.is_some_and(|m| {
                cfg!(feature = "local")
                    && models::supported()
                    && m.installed(p, false)
                    && (m.runtime != "faster-whisper" || cfg!(feature = "whisper"))
            }),
        );
    }
    if cfg.stt.engine == "online" || cfg.stt.fallback == "online" {
        checks.insert(
            "stt_credential_present",
            credentials::lookup_for(p, &cfg.stt.key_env, &cfg.stt.base_url)
                .is_ok_and(|k| k.is_some()),
        );
        if !cfg.cleanup.model.is_empty() {
            checks.insert(
                "cleanup_credential_present",
                credentials::lookup_for(p, &cfg.cleanup.key_env, &cfg.cleanup.base_url)
                    .is_ok_and(|k| k.is_some()),
            );
            checks.insert(
                "cleanup_consent",
                !crate::online::needs_consent(&cfg.cleanup),
            );
        }
    }
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    let mut capabilities = crate::platform::diagnostics(&cfg.app, &mut checks);
    #[cfg(not(all(feature = "desktop", target_os = "linux")))]
    let mut capabilities = json!({"automatic_paste":false,"direct_insertion":cfg!(all(windows,feature="desktop")),"manual_recording":false});
    capabilities["direct_16khz_mono"] = json!(input.unwrap_or(false));
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "engine":cfg.stt.engine,"backend":crate::config::resolve_backend(&cfg.app.backend),"capabilities":capabilities,"logical_cpus":models::logical_cores(),
            "memory_mb":total,"available_mb":available,"input_devices":devices.len(),"checks":checks,
            "desktop":cfg!(feature="desktop"),"version":crate::updates::embedded_version()
        }))?
    );
    ensure!(checks.values().all(|ok| *ok), "Some checks need attention.");
    Ok(())
}
