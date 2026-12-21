#![cfg_attr(windows, windows_subsystem = "windows")]

use anyhow::{Context, Result};
use caelum_native::{cli, profile::Profile};
use std::path::PathBuf;

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
fn take_path(args: &mut Vec<String>, name: &str) -> Result<Option<PathBuf>> {
    let Some(i) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    let value = args
        .get(i + 1)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .with_context(|| format!("Give {name} a path."))?;
    let path = PathBuf::from(value);
    args.drain(i..=i + 1);
    anyhow::ensure!(!args.iter().any(|s| s == name), "Give {name} only once.");
    Ok(Some(path))
}
fn run() -> Result<()> {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    #[cfg(windows)]
    if args == ["--upgrade-shortcuts"] || args == ["--remove-shortcuts"] {
        return caelum_native::platform::installer_shortcuts(args[0] == "--remove-shortcuts", None);
    }
    #[cfg(windows)]
    if let [flag, preview] = args.as_slice()
        && flag == "--upgrade-shortcuts"
    {
        return caelum_native::platform::installer_shortcuts(
            false,
            Some(std::path::Path::new(preview)),
        );
    }
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|a| a == "install-verified") {
        anyhow::ensure!(
            args.len() == 4,
            "Missing pending package, channel or version."
        );
        return caelum_native::updates::install_verified(
            std::path::Path::new(&args[1]),
            &args[2],
            &args[3],
        );
    }
    let profile = take_path(&mut args, "--profile")?;
    let config = take_path(&mut args, "--config")?;
    #[cfg(windows)]
    let config = if args == ["--restart-after-update"] && config.is_none() {
        args.clear();
        Some(caelum_native::updates::restart_config()?)
    } else {
        config
    };
    let replay = take_path(&mut args, "--input-wav")?;
    anyhow::ensure!(
        replay.is_none() || profile.is_some(),
        "WAV replay needs an isolated --profile."
    );
    let replay = replay.map(std::fs::canonicalize).transpose()?;
    if let Some(path) = &replay {
        anyhow::ensure!(path.is_file(), "Choose a WAV file.");
    }
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    if matches!(
        args.first().map(String::as_str),
        None | Some("app" | "open" | "--background" | "serve" | "hud-demo")
    ) {
        caelum_native::platform::prepare_graphics()?;
    }
    let mut p = Profile::open(profile)?;
    if let Some(path) = config {
        p.use_config(&path)?;
    }
    p.input_wav = replay;
    #[cfg(feature = "local")]
    if args == ["--nvidia-worker"] {
        return caelum_native::local::run_worker(&p);
    }
    if cli::handle(&p, &args)? {
        return Ok(());
    }
    #[cfg(feature = "desktop")]
    {
        let verb = args.first().map(String::as_str).unwrap_or("app");
        let Some(_instance) = caelum_native::platform::instance(&p, verb)? else {
            return Ok(());
        };
        caelum_native::ui::run(p, matches!(verb, "--background" | "serve"));
        #[cfg(target_os = "linux")]
        if caelum_native::ui::restart_requested() {
            use std::os::unix::process::CommandExt;
            // Replace the old process only after dropping its single-instance lock.
            drop(_instance);
            let err = std::process::Command::new("/opt/caelum/bin/caelum")
                .args(std::env::args_os().skip(1))
                .exec();
            return Err(err).context("Caelum updated. Reopen the application.");
        }
        Ok(())
    }
    #[cfg(not(feature = "desktop"))]
    anyhow::bail!("Build with the desktop feature to open Caelum.")
}

#[test]
fn profile_options_cannot_consume_a_safety_flag() {
    let mut args = vec![
        "--profile".into(),
        "--input-wav".into(),
        "example.wav".into(),
    ];
    assert!(take_path(&mut args, "--profile").is_err());
    let mut args = vec![
        "--profile".into(),
        "qa".into(),
        "--profile".into(),
        "other".into(),
    ];
    assert!(take_path(&mut args, "--profile").is_err());
    let mut args = vec![
        "--profile".into(),
        "qa testing".into(),
        "control".into(),
        "status".into(),
    ];
    assert_eq!(
        take_path(&mut args, "--profile").unwrap().unwrap(),
        PathBuf::from("qa testing")
    );
    assert_eq!(args, ["control", "status"]);
}
