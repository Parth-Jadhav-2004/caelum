use super::*;

pub(super) fn bytes(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else {
        format!("{} MB", n.div_ceil(1_000_000))
    }
}
impl Library {
    pub(super) fn transferring(&self, id: &str) -> bool {
        self.active.as_ref().is_some_and(|job| job.id == id)
            || self.queue.iter().any(|queued| queued == id)
    }

    pub(super) fn select_installed(
        &mut self,
        profile: &Profile,
        stt: &crate::config::Speech,
        id: &str,
    ) -> Result<()> {
        ensure!(
            self.installed.get(id) == Some(&true) && !self.transferring(id),
            "Wait for this model to finish downloading."
        );
        // Supersede automatic activation even if we exit during decoder validation.
        self.save_download_choice(profile, stt, None)?;
        self.pending = Some(id.into());
        self.activate_local = stt.engine != "local";
        Ok(())
    }

    fn discard_download(&mut self, profile: &Profile, m: &models::Model) -> Result<()> {
        m.cancel(profile)?;
        self.partial.remove(&m.id);
        self.paused.remove(&m.id);
        self.errors.remove(&m.id);
        Ok(())
    }

    fn save_download_choice(
        &mut self,
        profile: &Profile,
        stt: &crate::config::Speech,
        id: Option<&str>,
    ) -> Result<()> {
        models::save_pending_selection(profile, id)?;
        self.set_download_choice(id.map(str::to_owned), stt);
        Ok(())
    }

    fn set_download_choice(&mut self, id: Option<String>, stt: &crate::config::Speech) {
        // An online profile with local fallback is choosing its fallback decoder.
        // Otherwise a download from Online requests a switch after validation.
        self.activate_local = id.is_some() && stt.engine == "online" && stt.fallback != "local";
        self.pending = id;
    }
}

impl Workspace {
    pub(super) fn restore_pending_model(&mut self) {
        self.library.set_download_choice(None, &self.cfg.stt);
        if self.invalid.is_none() {
            match models::pending_selection(&self.profile) {
                Ok(selection) => self.library.set_download_choice(selection, &self.cfg.stt),
                Err(e) => self.error(format!("Could not restore the pending model. {e}")),
            }
        }
    }

    pub(super) fn queue_selection(&mut self, id: Option<&str>) -> Result<()> {
        self.library
            .save_download_choice(&self.profile, &self.cfg.stt, id)
    }

    fn can_switch_model(&self) -> bool {
        self.busy.is_none()
            && !self.phase.busy()
            && (self.phase != Phase::Retry
                || (self.retry_missing_model && self.cfg.stt.engine == "local"))
    }

    pub(super) fn refresh_models(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.library.refresh_id += 1;
        let refresh_id = self.library.refresh_id;
        let p = self.profile.clone();
        background(
            w,
            cx,
            move || {
                let mut installed = BTreeMap::new();
                let mut needs_check = BTreeSet::new();
                let mut partial = BTreeMap::new();
                for model in models::catalog() {
                    let ready = model.installed(&p, false);
                    if !ready && model.has_current_receipt(&p) {
                        needs_check.insert(model.id.clone());
                    }
                    installed.insert(model.id.clone(), ready);
                    partial.insert(model.id.clone(), model.partial(&p));
                }
                let available = fs2::available_space(&p.data).unwrap_or(u64::MAX);
                Ok((
                    installed,
                    needs_check,
                    partial,
                    models::storage_bytes(&p),
                    available,
                ))
            },
            move |v, result, w, cx| {
                if refresh_id != v.library.refresh_id {
                    return;
                }
                if let Ok((installed, needs_check, partial, storage, available)) = result {
                    v.library.installed = installed;
                    v.library.needs_check = needs_check;
                    v.library.partial = partial;
                    v.library.storage_bytes = storage;
                    v.library.available = available;
                    v.try_pending_model(w, cx);
                    if !v.progress.complete {
                        v.arm_practice(w);
                    }
                }
            },
        );
    }
    fn start_next(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.library.active.is_some() {
            return;
        }
        let Some(id) = self.library.queue.pop_front() else {
            return;
        };
        let Some(model) = models::find(&id) else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = async_channel::unbounded();
        self.library.paused.remove(&id);
        let received = self.library.partial.get(&id).copied().unwrap_or_default();
        self.library.active = Some(Transfer {
            id: id.clone(),
            stop: stop.clone(),
            cancel: false,
            from: model_picker::fraction(received, model.download_bytes),
            updated: std::time::Instant::now(),
            progress: models::Download {
                status: "Starting",
                received,
                total: model.download_bytes,
            },
        });
        let p = self.profile.clone();
        let task = cx.background_executor().spawn(async move {
            model.download(&p, &stop, |event| {
                let _ = tx.try_send(event);
            })
        });
        cx.spawn_in(w, async move |weak, cx| {
            while let Ok(event) = rx.recv().await {
                if weak
                    .update(cx, |view, cx| {
                        if let Some(active) = &mut view.library.active {
                            let now = std::time::Instant::now();
                            if event.total != 0 || active.progress.total != 0 {
                                active.from = if active.progress.total == 0 {
                                    0.
                                } else {
                                    active.width(now)
                                };
                                active.updated = now;
                            }
                            active.progress = event;
                        }
                        if view.page == Page::Models || !view.progress.complete {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = task.await;
            let _ = weak.update_in(cx, |view, w, cx| {
                let Some(active) = view.library.active.take() else {
                    return;
                };
                if active.cancel {
                    view.library.partial.remove(&model.id);
                    if let Err(e) = model.cancel(&view.profile) {
                        view.error(e.to_string());
                    } else {
                        view.info("Download cancelled.");
                    }
                } else if result.is_ok() {
                    view.library
                        .completed
                        .insert(model.id.clone(), std::time::Instant::now());
                    view.library.partial.remove(&model.id);
                    view.library.errors.remove(&model.id);
                    view.library.needs_check.remove(&model.id);
                    view.library.installed.insert(model.id.clone(), true);
                    if view.library.pending.as_ref() == Some(&model.id) {
                        view.try_pending_model(w, cx);
                    } else {
                        view.info(format!("{} is downloaded and verified.", model.label));
                    }
                } else if active.stop.load(Ordering::Acquire) {
                    view.library.paused.insert(model.id.clone());
                    view.library
                        .partial
                        .insert(model.id.clone(), active.progress.received);
                    view.info("Download paused. You can resume it later.");
                } else if let Err(error) = result {
                    view.library
                        .errors
                        .insert(model.id.clone(), error.to_string());
                    view.error(error.to_string());
                }
                view.refresh_models(w, cx);
                view.start_next(w, cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn model_action(
        &mut self,
        verb: &str,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let m = models::find(id).context("Unknown model.")?;
        if matches!(
            verb,
            "menu" | "ask-remove" | "remove" | "verify" | "download" | "use"
        ) {
            ensure!(
                !self.library.transferring(id) && self.library.loading.as_deref() != Some(id),
                "Wait for this model to finish."
            );
        }
        if matches!(verb, "ask-remove" | "remove") {
            ensure!(
                !self.model_in_use(id),
                "Select another speech model before removing this one."
            );
        }
        ensure!(
            !m.retired() || !matches!(verb, "choose" | "download" | "use"),
            "This model is retired. Choose another model."
        );
        if verb != "menu" {
            self.close_model_menu(w, cx);
        }
        match verb {
            "choose" => {
                if self.progress.complete && self.library.installed.get(id) == Some(&true) {
                    w.focus(&self.library.radios[id].focus, cx);
                    return self.model_action("use", id, w, cx);
                }
                self.library.selected = Some(id.into());
                self.notice = None;
                w.focus(&self.library.radios[id].focus, cx);
            }
            "all" => {
                self.library.card_order.clear();
                self.library.expanded = !self.library.expanded;
            }
            "menu" => self.toggle_model_menu(id, w.last_input_was_keyboard(), w, cx),
            "ask-remove" => {
                self.can_edit()?;
                self.ask(
                    format!("Remove {}?", m.label),
                    format!(
                        "This deletes the local model files and frees {}.",
                        bytes(m.disk_bytes)
                    ),
                    Cmd::Model("remove", id.to_owned()),
                    w,
                    cx,
                );
            }
            "download" => {
                ensure!(
                    self.busy.is_none(),
                    "Wait for the current operation to finish."
                );
                // Save a just-changed speech mode before recording the new selection.
                self.flush(w, cx)?;
                self.remember_card_order(cx);
                self.queue_selection(Some(id))?;
                self.library.completed.remove(id);
                self.library.selected = Some(id.into());
                self.library.errors.remove(id);
                self.library.queue.push_back(m.id.clone());
                self.notice = None;
                self.start_next(w, cx);
            }
            "cancel" | "pause" => {
                if verb == "cancel" && self.library.pending.as_deref() == Some(id) {
                    self.queue_selection(None)?;
                }
                if let Some(active) = &mut self.library.active
                    && active.id == id
                {
                    active.cancel = verb == "cancel";
                    active.stop.store(true, Ordering::Release);
                } else if let Some(i) = self.library.queue.iter().position(|v| v == id) {
                    self.library.queue.remove(i);
                } else if verb == "cancel" {
                    self.library.discard_download(&self.profile, m)?;
                    self.info("Download cancelled.");
                    self.refresh_models(w, cx);
                    return Ok(());
                }
                if verb == "cancel" {
                    self.library.paused.remove(id);
                    self.library.partial.remove(id);
                }
            }

            "use" => {
                self.can_edit()?;
                ensure!(
                    self.can_switch_model(),
                    "Retry or discard the last recording before switching models."
                );
                self.flush(w, cx)?;
                self.library
                    .select_installed(&self.profile, &self.cfg.stt, id)?;
                self.try_pending_model(w, cx);
            }
            "remove" | "verify" => {
                self.can_edit()?;
                let profile = self.profile.clone();
                let selected = if self.cfg.stt.engine == "local" || self.cfg.stt.fallback == "local"
                {
                    self.cfg.stt.local_model.clone()
                } else {
                    String::new()
                };
                let remove = verb == "remove";
                self.notice = None;
                self.busy = Some(if remove {
                    "Removing model…"
                } else {
                    MODEL_CHECK
                });
                background(
                    w,
                    cx,
                    move || {
                        if remove {
                            m.remove(&profile, &selected)?;
                        }
                        Ok(remove || m.verify(&profile)?["ok"] == true)
                    },
                    move |v, result, w, cx| {
                        v.busy = None;
                        match result {
                            Ok(true) => {
                                v.library.errors.remove(&m.id);
                                if remove {
                                    v.library.installed.insert(m.id.clone(), false);
                                    if v.library.selected.as_ref() == Some(&m.id) {
                                        v.library.selected = None;
                                    }
                                    v.info("Model removed.");
                                } else {
                                    v.info(format!("Verified files for {}.", m.label));
                                }
                            }
                            Ok(false) => {
                                v.library.errors.insert(
                                    m.id.clone(),
                                    format!(
                                        "Some files are damaged. Restore them and check again, or download them again ({}).",
                                        bytes(m.download_bytes)
                                    ),
                                );
                            }
                            Err(e) => {
                                v.library.errors.insert(m.id.clone(), e.to_string());
                                v.error(e.to_string());
                            }
                        }
                        v.refresh_models(w, cx);
                    },
                );
            }
            _ => bail!("Unknown model request."),
        }
        Ok(())
    }
    /// Only publish the candidate id after the decoder has been constructed.
    /// A download may finish while setup is testing the microphone.
    pub(super) fn try_pending_model(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.library.pending.clone() else {
            return;
        };
        if !self.can_switch_model()
            || self.library.loading.is_some()
            || self.library.transferring(&id)
            || self.library.installed.get(&id) != Some(&true)
        {
            return;
        }
        let activate_local = self.library.activate_local;
        if !activate_local && self.cfg.stt.engine != "local" && self.cfg.stt.fallback != "local" {
            self.library.pending = None;
            return;
        }
        let mut speech = self.cfg.stt.clone();
        let previous = speech.clone();
        if activate_local {
            speech.engine = "local".into();
            speech.fallback = "none".into();
        }
        speech.local_model = id.clone();
        self.library.loading = Some(id.clone());
        let engine = self.engine.clone();
        let profile = self.profile.clone();
        background(
            w,
            cx,
            move || {
                let files = models::find(&speech.local_model)
                    .context("Unknown model.")?
                    .read_lock(&profile)?;
                engine
                    .local
                    .prepare(&speech, Arc::new(AtomicBool::new(false)))?;
                Ok(files)
            },
            move |v, r, w, cx| {
                v.library.loading = None;
                if v.library.pending.as_ref() != Some(&id) {
                    v.try_pending_model(w, cx);
                    return;
                }
                if !v.can_switch_model() || v.cfg.stt != previous {
                    // Capture can start while a decoder is being prepared.
                    // Keep the queued selection and recheck it when idle.
                    v.engine.local.configure(&v.cfg.stt);
                    v.try_pending_model(w, cx);
                    return;
                }
                v.library.pending = None;
                v.library.activate_local = false;
                match r.and_then(|_files| {
                    let mut cfg = v.cfg.clone();
                    if activate_local {
                        cfg.stt.engine = "local".into();
                        cfg.stt.fallback = "none".into();
                    }
                    cfg.stt.local_model = id.clone();
                    let unchanged = v.cfg.stt.local_model == id;
                    v.store_settings(cfg, w, cx)?;
                    if unchanged {
                        v.queue_selection(None)?;
                    }
                    Ok(())
                }) {
                    Ok(()) => {
                        v.library.errors.remove(&id);
                        v.draft.stt.local_model = id.clone();
                        if activate_local {
                            v.draft.stt.engine = "local".into();
                            v.draft.stt.fallback = "none".into();
                        }
                        v.library.selected = Some(id);
                        if v.cfg.stt.engine == "local" {
                            v.checked("provider");
                        }
                        if v.progress.complete {
                            v.info("Local dictation is ready.");
                        } else {
                            v.arm_practice(w);
                        }
                    }
                    Err(e) => {
                        v.library.errors.insert(id, e.to_string());
                        v.error(e.to_string());
                    }
                }
            },
        );
    }
    pub(super) fn selected_model(&self, language: &str) -> Option<&'static models::Model> {
        self.library
            .selected
            .as_deref()
            .and_then(models::find)
            .or_else(|| self.library.pending.as_deref().and_then(models::find))
            .or_else(|| models::find(&self.draft.stt.local_model).filter(|m| !m.retired()))
            .or_else(|| {
                (!self.progress.complete)
                    .then(|| models::recommend(language).and_then(models::find))
                    .flatten()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, Library, Profile, Result, models};

    #[test]
    fn manual_choice_supersedes_download_without_stopping_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(Some(dir.path().to_owned()))?;
        let stt = Config::default().stt;
        let mut library = Library::default();
        let download = "parakeet-v3";
        let manual = "parakeet-v2";
        library.save_download_choice(&profile, &stt, Some(download))?;
        library.queue.push_back(download.into());
        library.installed.insert(manual.into(), true);
        // A refresh can observe the new receipt before the transfer callback runs.
        library.installed.insert(download.into(), true);
        assert_eq!(
            library
                .model_progress(models::find(download).unwrap())
                .unwrap()
                .status,
            "Queued"
        );
        assert!(library.select_installed(&profile, &stt, download).is_err());
        assert_eq!(
            models::pending_selection(&profile)?.as_deref(),
            Some(download)
        );
        library.select_installed(&profile, &stt, manual)?;
        assert!(library.transferring(download));
        assert_eq!(library.pending.as_deref(), Some(manual));
        assert!(library.activate_local);
        assert_eq!(models::pending_selection(&profile)?, None);
        Ok(())
    }

    #[test]
    fn discard_failed_download_clears_state_only_after_removing_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(Some(dir.path().to_owned()))?;
        let m = models::find("parakeet-v3").unwrap();
        let staging = profile.data.join("models/.download").join(&m.id);
        std::fs::create_dir_all(&staging)?;
        std::fs::write(staging.join("archive.tar.bz2.part"), b"partial")?;
        let mut library = Library::default();
        library.partial.insert(m.id.clone(), m.partial(&profile));
        library.errors.insert(m.id.clone(), "Interrupted".into());
        let lock = m.read_lock(&profile)?;
        assert!(library.discard_download(&profile, m).is_err());
        assert!(library.failed_partial(m));
        drop(lock);
        library.discard_download(&profile, m)?;
        assert!(!staging.exists());
        assert!(!library.errors.contains_key(&m.id));
        assert!(!library.partial.contains_key(&m.id));
        assert!(library.model_progress(m).is_none());
        Ok(())
    }

    #[test]
    fn online_download_survives_restart_without_switching_before_validation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(Some(dir.path().to_owned()))?;
        let mut cfg = Config::default();
        let mut library = Library::default();
        for id in ["parakeet-v3", "parakeet-v2"] {
            library.save_download_choice(&profile, &cfg.stt, Some(id))?;
            assert!(library.activate_local);
            assert_eq!(library.pending.as_deref(), Some(id));
        }
        let mut restored = Library::default();
        restored.set_download_choice(models::pending_selection(&profile)?, &cfg.stt);
        assert_eq!(restored.pending.as_deref(), Some("parakeet-v2"));
        assert!(restored.activate_local);
        assert!(restored.queue.is_empty());
        assert_eq!(cfg.stt.engine, "online");
        restored.save_download_choice(&profile, &cfg.stt, None)?;
        assert!(!restored.activate_local);
        assert_eq!(models::pending_selection(&profile)?, None);

        cfg.stt.fallback = "local".into();
        restored.save_download_choice(&profile, &cfg.stt, Some("parakeet-v3"))?;
        assert!(!restored.activate_local);
        assert_eq!(restored.pending.as_deref(), Some("parakeet-v3"));
        Ok(())
    }
}
