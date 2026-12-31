//! Loopback only. Requests contain synthetic samples and a one-time test key.
use caelum_native::{
    config::Config,
    credentials,
    online::{Failure, Online},
    profile::Profile,
};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::AtomicBool,
    thread,
};

fn with_profile(
    responses: Vec<(&'static str, &'static str)>,
    run: impl FnOnce(&Online, &mut Config, &Profile),
) -> Vec<Vec<u8>> {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", server.local_addr().unwrap());
    server.set_nonblocking(true).unwrap();
    let task = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut stream = loop {
                match server.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        thread::sleep(std::time::Duration::from_millis(5))
                    }
                    Err(e) => panic!("Expected another request on loopback: {e}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                if let Some(start) = request.windows(4).position(|s| s == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..start]).to_ascii_lowercase();
                    let length: usize = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
                        .unwrap_or(0);
                    if request.len() >= start + 4 + length {
                        break;
                    }
                }
            }
            write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            requests.push(request);
        }
        requests
    });
    let tmp = tempfile::tempdir().unwrap();
    let p = Profile::open(Some(tmp.path().into())).unwrap();
    let mut c = Config::default();
    c.stt.base_url = url.clone();
    c.cleanup.base_url = url;
    credentials::save_for(
        &p,
        &c.stt.key_env,
        &uuid::Uuid::new_v4().to_string(),
        [c.stt.base_url.as_str()],
    )
    .unwrap();
    let online = Online::new(p.clone()).unwrap();
    run(&online, &mut c, &p);
    task.join().unwrap()
}

#[test]
fn wav_request_model_list_dictionary_scope_and_refinement() {
    let requests = with_profile(
        vec![
            ("200 OK", r#"{"data":[{"id":"b"},{"id":"a"}]}"#),
            (
                "200 OK",
                r#"{"text":" hello sea lum","language":"en","words":[{"word":"hello","start":0.0,"end":0.2}]}"#,
            ),
            (
                "200 OK",
                r#"{"choices":[{"message":{"content":"Hello, sea lum."}}]}"#,
            ),
        ],
        |provider, cfg, _| {
            let cancel = AtomicBool::new(false);
            cfg.stt.vocabulary = "A synthetic phrase".into();
            cfg.cleanup
                .replacements
                .insert("sea lum".into(), "Local spelling".into());
            assert_eq!(
                provider
                    .models(&cfg.stt.base_url, &cfg.stt.key_env)
                    .unwrap(),
                ["a", "b"]
            );
            let transcript = provider
                .recognize(&cfg.stt, &[1; 16_000], 16_000, &cancel)
                .unwrap();
            assert_eq!(transcript.words[0].start, 1.);
            assert_eq!(
                provider
                    .cleanup(&cfg.cleanup, &transcript.text, "en", &cancel, || ())
                    .unwrap(),
                ("Hello, Local spelling.".into(), true)
            );
        },
    );
    let wav = &requests[1];
    assert!(wav.starts_with(b"POST /v1/audio/transcriptions "));
    assert!(wav.windows(4).any(|s| s == b"RIFF"));
    assert!(String::from_utf8_lossy(wav).contains("A synthetic phrase"));
    let request = String::from_utf8_lossy(&requests[2]);
    let refine = request.split_once("\r\n\r\n").unwrap().1;
    let body: serde_json::Value = serde_json::from_str(refine).unwrap();
    assert_eq!(body["messages"][1]["content"], "hello sea lum");
    assert!(!refine.contains("A synthetic phrase"));
    assert!(!refine.contains("Local spelling"));
}
#[test]
fn errors_are_sanitized_and_cleanup_can_fail_without_losing_words() {
    with_profile(
        vec![
            (
                "429 Too Many Requests",
                r#"{"error":{"code":"quota_exceeded","message":"sensitive body"}}"#,
            ),
            (
                "200 OK",
                r#"{"choices":[{"finish_reason":"length","message":{"content":"changed"}}]}"#,
            ),
        ],
        |provider, cfg, _| {
            let stop = AtomicBool::new(false);
            let err = provider
                .recognize(&cfg.stt, &[100; 1600], 0, &stop)
                .unwrap_err();
            assert_eq!(err, Failure::Quota);
            assert!(!err.to_string().contains("sensitive"));
            assert_eq!(
                provider
                    .cleanup(&cfg.cleanup, "test phrase", "en", &stop, || ())
                    .unwrap(),
                ("test phrase".into(), false)
            );
            cfg.cleanup.model = "contributor".into();
            assert_eq!(
                provider
                    .cleanup(&cfg.cleanup, "test phrase", "en", &stop, || panic!())
                    .unwrap(),
                ("test phrase".into(), false)
            );
            stop.store(true, std::sync::atomic::Ordering::Release);
            assert_eq!(
                provider.recognize(&cfg.stt, &[], 0, &stop).unwrap_err(),
                Failure::Cancelled
            );
        },
    );
}

#[test]
fn custom_provider_validates_and_transcribes_without_a_groq_key() {
    use caelum_native::online::TrialKeys;
    use zeroize::Zeroizing;
    let requests = with_profile(
        vec![
            ("200 OK", r#"{"data":[{"id":"vendor/speech"}]}"#),
            ("200 OK", r#"{"text":"hello from a different provider"}"#),
        ],
        |provider, cfg, profile| {
            credentials::delete(profile, &cfg.stt.key_env).unwrap();
            cfg.stt.key_env = "VENDOR_API_KEY".into();
            cfg.stt.model = "vendor/speech".into();
            cfg.cleanup.model.clear();
            let stop = AtomicBool::new(false);
            let keys = TrialKeys::from([(
                cfg.stt.key_env.clone(),
                Zeroizing::new("synthetic-vendor".into()),
            )]);
            provider.validate_keys(cfg, keys, &stop).unwrap();
            let response = provider.recognize(&cfg.stt, &[1; 1600], 0, &stop).unwrap();
            assert_eq!(response.text, "hello from a different provider");
            assert!(response.words.is_empty());
        },
    );
    assert!(requests[0].starts_with(b"GET /v1/models "));
    assert!(requests[1].starts_with(b"POST /v1/audio/transcriptions "));
    for request in &requests {
        assert!(
            String::from_utf8_lossy(request)
                .to_lowercase()
                .contains("bearer synthetic-vendor")
        );
    }
    let upload = String::from_utf8_lossy(&requests[1]);
    assert!(upload.contains("vendor/speech"));
    assert!(!upload.contains("verbose_json") && !upload.contains("timestamp_granularities"));
}

#[test]
fn provider_validation_uses_temporary_keys_and_never_persists_a_rejected_key() {
    use caelum_native::online::TrialKeys;
    use zeroize::Zeroizing;
    let requests = with_profile(
        vec![
            ("401 Unauthorized", "{}"),
            ("200 OK", r#"{"data":[{"id":"old"}]}"#),
            ("200 OK", r#"{"data":[{"id":"ok"}]}"#),
            ("200 OK", r#"{"data":[{"id":"ok"}]}"#),
        ],
        |provider, cfg, _| {
            cfg.cleanup.model.clear();
            cfg.stt.model = "ok".into();
            let keys = || {
                TrialKeys::from([(
                    cfg.stt.key_env.clone(),
                    Zeroizing::new("synthetic-replacement".into()),
                )])
            };
            assert_eq!(
                provider.validate_keys(cfg, keys(), &AtomicBool::new(true)),
                Err(Failure::Cancelled)
            );
            assert_eq!(
                provider.validate_keys(cfg, keys(), &AtomicBool::new(false)),
                Err(Failure::InvalidKey)
            );
            assert_eq!(
                provider
                    .models(&cfg.stt.base_url, &cfg.stt.key_env)
                    .unwrap(),
                ["old"]
            );
            provider
                .validate_keys(cfg, keys(), &AtomicBool::new(false))
                .unwrap();
            provider.verify(cfg).unwrap();
        },
    );
    let replacement = |i: usize| {
        String::from_utf8_lossy(&requests[i])
            .to_lowercase()
            .contains("bearer synthetic-replacement")
    };
    assert!(replacement(0) && !replacement(1) && replacement(2) && replacement(3));
}

#[test]
fn online_benchmark_requires_explicit_upload_and_writes_only_metrics() {
    use caelum_native::{audio, cli};
    use std::fs;
    const RESPONSE: &str = r#"{"text":"unprinted example","language":"en","words":[{"word":"unprinted","start":0.0,"end":0.1}]}"#;
    let requests = with_profile(vec![("200 OK", RESPONSE); 2], |_, cfg, p| {
        cfg.cleanup.model.clear();
        p.save(cfg).unwrap();
        let manifest = p.data.join("manifest.json");
        let output = p.data.join("metrics.json");
        let clip = audio::wav(&[2000; 3200]);
        fs::write(p.data.join("clip.wav"), &clip).unwrap();
        fs::write(p.data.join("label.txt"), "Unprinted example.").unwrap();
        fs::write(&manifest, r#"[{"id":"test","audio":"clip.wav","reference":"label.txt","expected":["unprinted"],"unexpected":["other"]}]"#).unwrap();
        let mut args = [
            "benchmark",
            manifest.to_str().unwrap(),
            "--repeat",
            "1",
            "--engine",
            "online",
            "--output",
            output.to_str().unwrap(),
        ]
        .map(String::from)
        .to_vec();
        assert!(
            cli::handle(p, &args)
                .unwrap_err()
                .to_string()
                .contains("--allow-upload")
        );
        assert!(!output.exists());
        args.push("--allow-upload".into());
        let mut local = cfg.clone();
        local.stt.engine = "local".into();
        local.stt.local_model = "parakeet-110m".into();
        p.save(&local).unwrap();
        assert!(
            cli::handle(p, &args)
                .unwrap_err()
                .to_string()
                .contains("online speech service")
        );
        assert!(!output.exists());
        p.save(cfg).unwrap();
        assert!(cli::handle(p, &args).unwrap());
        let json = fs::read_to_string(&output).unwrap();
        assert!(!json.to_lowercase().contains("unprinted"));
        assert!(!json.contains("clip.wav"));
        assert!(!json.contains("127.0.0.1"));
        let report: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(report["runs"].as_array().unwrap().len(), 2);
        for strategy in ["single", "chunked"] {
            let stats = &report["summary"][strategy];
            assert_eq!(stats["error_rate"], 0.0);
            assert_eq!(stats["mean_raw_wer"], 0.0);
            assert_eq!(stats["http_calls"], 1);
            assert_eq!(stats["uploaded_audio_bytes"], clip.len());
        }
        for row in report["runs"].as_array().unwrap() {
            assert_eq!(row["word_timestamps"], 1);
            assert_eq!(row["raw_literals"]["exact"], 1);
            assert_eq!(row["final_literals"]["unintended"], 0);
        }
        assert_eq!(p.load().unwrap(), *cfg);
        assert_eq!(
            fs::read_dir(&p.data).unwrap().count(),
            4,
            "replay must not create a history database"
        );
    });
    assert!(
        requests
            .iter()
            .all(|r| r.starts_with(b"POST /v1/audio/transcriptions "))
    );
}

#[test]
fn cloud_and_fallback_send_base_language_without_changing_local_script() {
    use caelum_native::speech::Engine;
    use std::sync::Arc;

    let requests = with_profile(vec![("200 OK", r#"{"text":"example"}"#); 4], |_, cfg, p| {
        let engine = Engine::new(p.clone());
        cfg.cleanup.model.clear();
        cfg.stt.local_model = "tinyasr-zh".into();
        for (primary, fallback, language) in [
            ("online", "none", "zh-Hant"),
            ("local", "online", "ZH_hant_TW"),
            ("online", "none", "uk"),
            ("online", "none", ""),
        ] {
            cfg.stt.engine = primary.into();
            cfg.stt.fallback = fallback.into();
            cfg.stt.language = language.into();
            let entry = engine
                .run(
                    cfg,
                    Arc::new(vec![2048; 16_000]),
                    None,
                    Arc::new(AtomicBool::new(false)),
                    || {},
                )
                .unwrap();
            assert_eq!(entry.engine, "online");
            assert_eq!(cfg.stt.language, language);
        }
    });
    for (request, expected) in requests.iter().zip(["zh", "zh", "uk", ""]) {
        let form = String::from_utf8_lossy(request);
        let field = form.split_once("name=\"language\"\r\n\r\n");
        if expected.is_empty() {
            assert!(field.is_none());
        } else {
            assert_eq!(field.unwrap().1.lines().next(), Some(expected));
        }
    }
}

#[test]
fn fallback_uses_the_successful_providers_dictionary_scope_and_model() {
    use caelum_native::speech::Engine;
    use std::sync::Arc;

    let ok = (
        "200 OK",
        r#"{"text":"Start sea lum at 12.35 stop","language":"en"}"#,
    );
    let requests = with_profile(
        vec![
            ok,
            ok,
            (
                "401 Unauthorized",
                r#"{"error":{"code":"invalid_api_key"}}"#,
            ),
            (
                "429 Too Many Requests",
                r#"{"error":{"code":"quota_exceeded"}}"#,
            ),
        ],
        |_, cfg, profile| {
            cfg.stt.engine = "local".into();
            cfg.stt.fallback = "none".into();
            cfg.cleanup.model.clear();
            cfg.cleanup
                .replacements
                .insert("sea lum".into(), "Caelum".into());
            cfg.cleanup
                .replacements
                .insert("Caelum".into(), "second pass".into());
            let engine = Engine::new(profile.clone());
            let pcm = Arc::new(vec![2048; 16_000]);
            let run = |config: &Config, cancel| {
                engine.run(
                    config,
                    pcm.clone(),
                    None,
                    Arc::new(AtomicBool::new(cancel)),
                    || panic!("No refinement configured"),
                )
            };
            let missing = run(cfg, false)
                .err()
                .expect("An absent model must not upload by default");
            assert!(matches!(
                missing,
                Failure::MissingModel | Failure::LocalSetup
            ));
            cfg.stt.fallback = "online".into();
            assert_eq!(run(cfg, true).err(), Some(Failure::Cancelled));
            for (apply, expected) in [
                (false, "Start sea lum at 12.35 stop"),
                (true, "Start Caelum at 12.35 stop"),
            ] {
                cfg.cleanup.online_replacements = apply;
                let entry = run(cfg, false).unwrap();
                assert_eq!(entry.engine, "online");
                assert_eq!(entry.stt_model, cfg.stt.model);
                assert_eq!(entry.final_transcript, expected);
                assert_eq!(
                    entry.word_count as usize,
                    expected.split_whitespace().count()
                );
                assert_eq!(entry.duration_ms, 1000.);
            }
            cfg.stt.engine = "online".into();
            cfg.stt.fallback = "local".into();
            assert_eq!(run(cfg, false).err(), Some(Failure::InvalidKey));
            assert_eq!(run(cfg, false).err(), Some(missing));
        },
    );
    assert_eq!(requests.len(), 4);
    for request in requests {
        assert!(request.starts_with(b"POST /v1/audio/transcriptions "));
        let payload = request.windows(4).position(|s| s == b"RIFF").unwrap();
        let pcm = &request[payload + 44..][..32_000];
        assert!(
            pcm.as_chunks::<2>()
                .0
                .iter()
                .all(|pair| *pair == 2048i16.to_le_bytes())
        );
    }
}

#[test]
fn refinement_budget_counts_the_preserved_layout_before_trimming() {
    let content = format!("{}.", "é".repeat(151));
    let requests = with_profile(
        vec![("200 OK", r#"{"choices":[{"message":{"content":"wrong"}}]}"#)],
        |provider, cfg, _| {
            let raw = format!("{content} New line.");
            let result = provider
                .cleanup(&cfg.cleanup, &raw, "en", &AtomicBool::new(false), || ())
                .unwrap();
            assert_eq!(result.0, format!("{content}\n"));
        },
    );
    let request = String::from_utf8_lossy(&requests[0]);
    let body: serde_json::Value =
        serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["messages"][1]["content"], content);
    assert_eq!(body["max_tokens"], 306);
}
