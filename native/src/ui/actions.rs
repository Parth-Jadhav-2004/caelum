use super::*;
impl Workspace {
    pub(super) fn can_edit(&self) -> Result<()> {
        ensure!(
            self.busy.is_none(),
            "Wait for the current operation to finish."
        );
        ensure!(
            !self.phase.busy(),
            "Finish or cancel the recording before changing settings."
        );
        Ok(())
    }
    pub(super) fn persist(
        &mut self,
        next: Config,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.store_settings(next, w, cx)?;
        self.restore(w, cx);
        Ok(())
    }
    // The same draft is used by every page. Saving must leave the selection,
    // caret and in-progress text alone, including fast consecutive edits.
    pub(super) fn schedule_save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.progress.complete || self.shell.manage_keys || !self.dirty {
            return;
        }
        self.shell.save_id += 1;
        let id = self.shell.save_id;
        cx.spawn_in(w, async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = weak.update_in(cx, |v, w, cx| {
                if id != v.shell.save_id {
                    return;
                }
                let _ = v.flush(w, cx);
                cx.notify();
            });
        })
        .detach()
    }
    pub(super) fn flush(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if !self.progress.complete || self.shell.manage_keys || !self.dirty {
            return Ok(());
        }
        let result = self.save_draft(w, cx);
        if let Err(error) = &result {
            self.failed_save(error, cx);
        }
        result
    }
    fn save_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let next = self.draft_values(cx)?;
        platform::validate_hotkey(&self.cfg.app, &next.app)?;
        if self.cfg != next {
            self.store_settings(next, w, cx)?;
        }
        self.draft = self.cfg.clone();
        self.dirty = false;
        self.feedback.saved();
        self.notice = None;
        self.shell.save_id += 1;
        Ok(())
    }
    pub(super) fn store_settings(
        &mut self,
        next: Config,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut progress = self.progress.clone();
        if !progress.complete {
            progress.invalidate(&self.cfg, &next);
        }
        self.profile.save(&next)?;
        if !progress.complete
            && let Err(error) = self.profile.save_progress(&progress, &next)
        {
            self.profile.save(&self.cfg).context(
                "Settings were saved, but setup could not be updated. Reload your settings.",
            )?;
            return Err(error);
        }
        if (self.cfg.stt.engine != next.stt.engine
            || self.cfg.stt.local_model != next.stt.local_model)
            && (next.stt.engine == "online" || !next.stt.local_model.is_empty())
        {
            // Only retire the deferred choice after both files were saved.
            self.library.pending = None;
            self.library.activate_local = false;
            if let Err(e) = models::save_pending_selection(&self.profile, None) {
                self.error(format!(
                    "The pending model choice could not be cleared. {e}"
                ));
            }
        }
        let channel_changed = self.cfg.desktop.update_channel != next.desktop.update_channel;
        if channel_changed {
            self.reset_updates();
        }
        let keys_changed = self.cfg.stt.key_env != next.stt.key_env
            || self.cfg.cleanup.key_env != next.cleanup.key_env;
        let refresh = self.cfg.desktop != next.desktop;
        self.cfg = next;
        self.progress = progress;
        self.host.configure(&self.cfg.app);
        self.control.send(CaptureAction::Configure {
            cfg: Arc::new(self.cfg.clone()),
            enabled: self.progress.complete,
        });
        if channel_changed
            && self.progress.complete
            && !self.profile.isolated
            && updates::supported()
        {
            self.check_pending(release::Check::Channel, w, cx);
        }
        if keys_changed {
            self.key_info();
        }
        if refresh {
            self.refresh(w, cx);
        }
        Ok(())
    }
    fn verify_connection(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.can_edit()?;
        let next = self.draft_values(cx)?;
        platform::validate_hotkey(&self.cfg.app, &next.app)?;
        let local = next.stt.engine == "local" || next.stt.fallback == "local";
        let online = next.stt.engine == "online" || next.stt.fallback == "online";
        if online {
            ensure!(
                self.progress.complete
                    || self.provider_checked
                    || self.progress.checks.contains("provider"),
                "Review online processing before checking the connection."
            );
            ensure!(
                !online::needs_consent(&next.cleanup),
                "Review how this contributor model uses your transcript first."
            );
            ensure!(!next.stt.model.is_empty(), "Choose a speech model.");
            ensure!(
                self.value("stt-secret", cx).is_empty()
                    && self.value("cleanup-secret", cx).is_empty(),
                "Save or clear the key you entered first."
            );
        }
        if local {
            ensure!(
                !next.stt.local_model.is_empty(),
                "Select an installed offline model first."
            );
        }
        let (engine, settings) = (self.engine.clone(), next.clone());
        self.busy = Some(PROVIDER_CHECK);
        background(
            w,
            cx,
            move || {
                let stop = Arc::new(AtomicBool::new(false));
                engine.verify(&settings, stop)?;
                Ok(())
            },
            move |v, result, w, cx| {
                v.busy = None;
                match result.and_then(|_| v.persist(next, w, cx)) {
                    Ok(()) => {
                        v.checked("provider");
                        v.info("Connection verified.");
                    }
                    Err(error) => v.error(error.to_string()),
                }
            },
        );
        Ok(())
    }
    pub(super) fn go(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        self.update_settings_backdrop(page, w, cx);
        self.end_edit();
        self.shell.menu = None;
        if self.shell.manage_keys {
            self.restore(w, cx);
            self.wizard.revealed = false;
        }
        self.shell.palette = false;
        self.shell.drawer = false;
        self.shell.manage_keys = false;
        w.focus(&self.heading_focus, cx);
        let returning = self.page == Page::Settings && self.shell.previous == Some(page);
        if page == Page::Settings {
            self.shell.settings_scroll = ScrollHandle::new();
        } else if !returning {
            self.reset_scroll();
        }
        self.library.menu = None;
        self.library.preview = None;
        if page == Page::Settings && self.page != page {
            self.shell.previous = Some(self.page);
            self.tab = Tab::Appearance;
        }
        self.page = page;
        self.shell.detail_return = None;
        self.expanded = None;
        if !returning && page != Page::Settings {
            self.opened = None;
        }
        self.notice = None;
        self.end_test();
        if !returning && matches!(page, Page::Home | Page::History | Page::Insights) {
            self.limit = 50;
            self.query.clear();
            self.put("query", "", w, cx);
            self.refresh(w, cx);
        }
        if matches!(page, Page::Settings | Page::Models) {
            self.refresh_devices(w, cx);
            self.key_info();
        }
    }
    fn choose(
        &mut self,
        key: &str,
        value: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.can_edit()?;
        self.shell.menu = None;
        if self.library.activate_local
            && (key == "online-model" || (key == "engine" && value == "online"))
        {
            self.queue_selection(None)?;
        }
        let cfg = &mut self.draft;
        match key {
            "key-select" => {
                self.wizard.cleanup = value == "cleanup";
                self.wizard.revealed = false;
                for id in ["stt-secret", "cleanup-secret"] {
                    self.fields[id].update(cx, |s, cx| s.set_masked(true, w, cx));
                }
                return Ok(());
            }
            "online-model" => {
                if cfg.stt.engine != "online" {
                    self.provider_checked = false;
                    cfg.stt.engine = "online".into();
                    cfg.stt.fallback = "none".into();
                }
                self.put("stt-model", value, w, cx);
            }
            "engine" => {
                if cfg.stt.engine == value {
                    return Ok(());
                }
                self.provider_checked = false;
                cfg.stt.engine = value.into();
                cfg.stt.fallback = "none".into();
            }
            "fallback" => cfg.stt.fallback = value.into(),
            "strategy" => cfg.app.strategy = value.into(),
            "device" => cfg.stt.local_device = value.into(),
            "provider" => {
                if self.progress.complete && !self.shell.manage_keys {
                    self.execute(Cmd::ManageKeys, w, cx)?;
                }
                if settings::provider_id(&self.value("stt-url", cx)) == value {
                    return Ok(());
                }
                let (url, model) = match value {
                    "groq" => (online::GROQ, "whisper-large-v3-turbo"),
                    "openrouter" => (online::OPENROUTER, "openai/whisper-large-v3-turbo"),
                    "openai" => (online::OPENAI, "whisper-1"),
                    "custom" => ("", ""),
                    _ => bail!("Unknown provider."),
                };
                self.hide_keys(w, cx);
                self.wizard.cleanup = false;
                self.wizard.training = false;
                self.provider_checked = false;
                for (field, text) in [
                    ("stt-url", url),
                    ("stt-model", model),
                    ("cleanup-url", url),
                    ("cleanup-model", ""),
                ] {
                    self.put(field, text, w, cx);
                }
                self.dirty = true;
                self.notice = None;
                self.reset_scroll();
                return Ok(());
            }
            "appearance" => cfg.desktop.theme = value.into(),
            "accent" => cfg.desktop.color_theme = value.into(),
            "mode" => cfg.app.recording_mode = value.into(),
            "mic" => {
                cfg.app.microphone = (!value.is_empty()).then(|| Microphone::Name(value.into()));
                self.expanded = None;
            }
            "channel" => cfg.desktop.update_channel = value.into(),
            "backend" => cfg.app.backend = value.into(),
            "reasoning" => cfg.cleanup.reasoning_effort = value.into(),
            "speech-model" | "cleanup-model" => {
                self.put(
                    if key == "speech-model" {
                        "stt-model"
                    } else {
                        "cleanup-model"
                    },
                    value,
                    w,
                    cx,
                );
            }
            "language" => self.put("language", value, w, cx),
            "alternate" => {
                let mut next = cfg.app.clone();
                next.alternate_hotkey = value.into();
                platform::validate_hotkey(&self.cfg.app, &next)?;
                cfg.app = next;
            }
            "shortcut" => {
                let mut next = cfg.app.clone();
                next.hotkey = value.into();
                platform::validate_hotkey(&self.cfg.app, &next)?;
                self.put("hotkey", value, w, cx);
            }
            "retention" => {
                cfg.desktop.history_forever = value == "forever";
                if !cfg.desktop.history_forever {
                    self.put("retention", value, w, cx);
                }
            }
            "idle" => self.put("idle", value, w, cx),
            _ => bail!("Unknown selection."),
        }
        self.end_test();
        self.dirty = true;
        self.notice = None;
        if matches!(key, "appearance" | "accent") {
            self.apply_theme(w, cx);
        }
        if self.progress.complete
            && matches!(key, "engine" | "online-model" | "shortcut" | "alternate")
        {
            // Apply the new route or binding before the next shortcut press.
            self.flush(w, cx)?;
        } else if !self.progress.complete && matches!(key, "mic" | "shortcut" | "mode") {
            self.save_setup_changes(w, cx)?;
            if key == "mic" {
                self.shell.mic_passed = false;
                self.control.send(CaptureAction::TestMicrophone);
            }
        } else {
            self.schedule_save(w, cx);
        }
        Ok(())
    }
    fn toggle(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if key == "pill" {
            let enabled = !self.pill_enabled;
            crate::profile::write_private(
                &self.profile.config.join("recording-pill.json"),
                &serde_json::to_vec(&enabled)?,
            )?;
            self.pill_enabled = enabled;
            self.sync_pill(cx);
            return Ok(());
        }
        self.can_edit()?;
        let d = &mut self.draft.desktop;
        match key {
            "history" => d.history_enabled = !d.history_enabled,
            "updates" => d.check_updates = !d.check_updates,
            "auto-install" => d.auto_install = !d.auto_install,
            "online-rules" => {
                self.draft.cleanup.online_replacements = !self.draft.cleanup.online_replacements
            }
            _ => bail!("Unknown switch."),
        }
        self.dirty = true;
        self.schedule_save(w, cx);
        Ok(())
    }
    pub(super) fn complete(
        &mut self,
        skip: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.can_edit()?;
        ensure!(!self.dirty, "Save your settings first.");
        let mut next = self.progress.clone();
        next.finish(&self.cfg, skip)?;
        self.profile.save_progress(&next, &self.cfg)?;
        self.progress = next;
        resize_desktop(w, cx);
        self.sync_pill(cx);
        self.put("practice", "", w, cx);
        self.control.send(CaptureAction::ArmPractice(None));
        self.control.send(CaptureAction::Configure {
            cfg: Arc::new(self.cfg.clone()),
            enabled: true,
        });
        self.go(Page::Home, w, cx);
        Ok(())
    }
    fn reload(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let cfg = self.profile.load()?;
        self.progress = self.profile.progress(&cfg)?;
        self.wizard = setup_flow::Wizard::resume(&self.progress);
        self.cfg = cfg;
        self.reset_updates();
        self.key_info();
        self.invalid = None;
        self.pill_enabled = pill::enabled(&self.profile)?;
        self.sync_pill(cx);
        self.notice = None;
        self.restore_pending_model();
        self.refresh_models(w, cx);
        self.restore(w, cx);
        w.focus(
            if self.progress.complete {
                &self.heading_focus
            } else {
                &self.focus
            },
            cx,
        );
        self.host.configure(&self.cfg.app);
        self.control.send(CaptureAction::Configure {
            cfg: Arc::new(self.cfg.clone()),
            enabled: self.progress.complete,
        });
        self.refresh(w, cx);
        if self.progress.complete && !self.profile.isolated && updates::supported() {
            self.check_pending(release::Check::Settings, w, cx);
        }
        Ok(())
    }

    pub(super) fn dispatch(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.execute(cmd, w, cx) {
            let message = error.to_string();
            if !self.feedback.is_save_error(&message) {
                self.error(message);
            }
        }
        cx.notify();
    }
    fn execute(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        match cmd {
            Cmd::Page(page) => {
                if self.progress.complete {
                    self.go(page, w, cx);
                } else {
                    self.shell.palette = false;
                    self.return_focus(w, cx);
                }
            }
            Cmd::Tab(tab) => {
                if self.page != Page::Settings || self.shell.drawer {
                    self.go(Page::Settings, w, cx);
                }
                self.shell.settings_scroll = ScrollHandle::new();
                self.end_edit();
                self.shell.menu = None;
                self.library.menu = None;
                self.tab = tab;
                self.expanded = None;
                self.notice = None;
                self.end_test();
            }
            Cmd::Help => cx.open_url("https://github.com/Parth-Jadhav-2004/caelum#help"),
            Cmd::Palette => {
                self.close_model_menu(w, cx);
                self.shell.palette = !self.shell.palette;
                if self.shell.palette {
                    self.save_focus(w, cx);
                    self.shell.index = 0;
                    self.put("command", "", w, cx);
                    self.fields["command"].update(cx, |s, cx| s.focus(w, cx));
                } else {
                    self.return_focus(w, cx);
                }
            }
            Cmd::ManageKeys => {
                self.flush(w, cx)?;
                self.shell.palette = false;
                self.shell.manage_keys = true;
                self.restore(w, cx);
                self.notice = None;
                self.reset_scroll();
                self.wizard = setup_flow::Wizard {
                    step: 2,
                    ..Default::default()
                };
                self.provider_checked = false;
                self.key_info();
                w.focus(&self.focus, cx);
            }
            Cmd::Sidebar if self.shell.width < 768. => {
                self.shell.drawer = !self.shell.drawer;
                if self.shell.drawer {
                    self.save_focus(w, cx);
                    w.focus(&self.overlay[1], cx);
                } else {
                    self.return_focus(w, cx);
                }
            }
            Cmd::Sidebar => {}
            Cmd::Feedback(action) => self.feedback_action(action, w, cx),
            Cmd::Dismiss => self.notice = None,
            Cmd::Releases => cx.open_url("https://github.com/Parth-Jadhav-2004/caelum/releases"),
            Cmd::Control(action) => self.control.send(action),
            Cmd::Choose(key, value) => self.choose(key, &value, w, cx)?,
            Cmd::Toggle(key) => self.toggle(key, w, cx)?,
            Cmd::Expand(key) => {
                self.expanded = (self.expanded != Some(key)).then_some(key);
                if self.expanded == Some("setup-mic") {
                    self.refresh_devices(w, cx);
                }
            }
            Cmd::ListenShortcut | Cmd::ListenAlternate => {
                self.shell.alternate = matches!(cmd, Cmd::ListenAlternate);
                self.can_edit()?;
                self.end_test();
                w.focus(&self.focus, cx);
                self.shell.shortcut = Some(Vec::new());
                self.control.send(CaptureAction::TestShortcut(true));
            }
            Cmd::Menu(menu) => {
                self.end_edit();
                self.expanded = None;
                self.shell.menu = if self
                    .shell
                    .menu
                    .as_ref()
                    .is_some_and(|active| active.key == menu.key)
                {
                    None
                } else {
                    Some(menu)
                };
            }
            Cmd::OpenMic => {
                self.can_edit()?;
                self.flush(w, cx)?;
                self.save_focus(w, cx);
                self.shell.mic = true;
                w.focus(&self.overlay[1], cx);
                self.execute(Cmd::TestMic, w, cx)?;
            }
            Cmd::CloseMic => {
                if self.kind == Kind::Microphone && self.phase.busy() {
                    self.control.send(CaptureAction::Cancel);
                }
                self.shell.mic = false;
                self.notice = None;
                self.return_focus(w, cx);
            }
            Cmd::Verify => self.verify_connection(w, cx)?,
            Cmd::RemoveKey(cleanup) => self.remove_key(cleanup, w, cx)?,
            Cmd::Consent => {
                let mut next = self.draft_values(cx)?;
                next.cleanup.contributor_consent = online::consent_scope(&next.cleanup);
                self.draft = next;
                self.dirty = true;
                self.schedule_save(w, cx);
            }
            Cmd::TestMic => {
                self.can_edit()?;
                ensure!(!self.dirty, "Save your microphone selection first.");
                self.shell.mic_passed = false;
                self.notice = None;
                self.control.send(CaptureAction::TestMicrophone);
            }
            Cmd::Wizard(action) => self.wizard_action(action, w, cx)?,
            Cmd::Reset => {
                if let Some(recovery) = &mut self.invalid {
                    recovery.reset(&self.profile);
                    if recovery.complete() {
                        w.focus(&self.overlay[0], cx);
                    }
                }
            }
            Cmd::Reload => {
                if let Err(error) = self.reload(w, cx) {
                    if let Some(recovery) = &mut self.invalid {
                        recovery.retry_failed(error);
                    } else {
                        return Err(error);
                    }
                }
            }
            Cmd::Startup => {
                self.can_edit()?;
                let profile = self.profile.clone();
                let next = !self.autostart;
                self.busy = Some("Updating login startup…");
                background(
                    w,
                    cx,
                    move || platform::set_autostart(&profile, next),
                    move |v, r, _, _| {
                        v.busy = None;
                        match r {
                            Ok(()) => v.autostart = next,
                            Err(e) => v.error(e.to_string()),
                        }
                    },
                );
            }
            Cmd::Launcher => {
                platform::install_launcher(&self.profile)?;
                self.info("Added to app launcher.");
            }
            Cmd::CopyTranscript(id) => {
                if !self.page.can_copy_transcript() {
                    return Ok(());
                }
                let transcript = self
                    .activity
                    .saved_transcript(&id)
                    .context("Could not copy this entry. Check History and try again.")?;
                cx.write_to_clipboard(ClipboardItem::new_string(transcript.to_owned()));
                self.copied = Some(id);
                self.copy_reset = Some(cx.spawn_in(w, async move |weak, cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    let _ = weak.update(cx, |v, cx| {
                        v.copied = None;
                        cx.notify();
                    });
                }));
            }
            Cmd::View(id) => {
                self.opened = (self.opened.as_ref() != Some(&id)).then_some(id);
                if self.page == Page::History {
                    if self.opened.is_some() {
                        self.shell.detail_return = w.focused(cx);
                        w.focus(&self.detail_focus, cx);
                    } else if let Some(handle) = self.shell.detail_return.take() {
                        w.focus(&handle, cx);
                    }
                }
            }
            Cmd::Correct(text) => {
                self.save_focus(w, cx);
                self.put("correction", text.trim(), w, cx);
                self.put("spelling", "", w, cx);
                self.shell.correction = Some(text);
                self.areas["correction"].update(cx, |s, cx| s.focus(w, cx));
            }
            Cmd::SaveCorrection => {
                self.can_edit()?;
                ensure!(
                    self.correction_preview(cx).is_some_and(|(_, n)| n > 0),
                    "The heard phrase must match the transcript."
                );
                let mut cfg = self.cfg.clone();
                cfg.cleanup.replacements.insert(
                    self.value("correction", cx).trim().into(),
                    self.value("spelling", cx),
                );
                self.persist(cfg, w, cx)?;
                self.shell.correction = None;
                self.put("correction", "", w, cx);
                self.put("spelling", "", w, cx);
                self.return_focus(w, cx);
            }
            Cmd::Delete(id) => {
                self.can_edit()?;
                if id.is_none() && self.page == Page::History {
                    if !self.activity.can_delete_all() {
                        return Ok(());
                    }
                    self.expanded = None;
                    w.focus(&self.history_menu_focus, cx);
                }
                let p = self.profile.clone();
                let clear = self
                    .latest
                    .as_ref()
                    .is_some_and(|e| id.as_ref().is_none_or(|id| *id == e.id));
                self.busy = Some("Deleting saved text…");
                background(
                    w,
                    cx,
                    move || History::open(&p)?.delete(id.as_deref()),
                    move |v, result, w, cx| {
                        v.busy = None;
                        match result {
                            Ok(()) => {
                                v.opened = None;
                                if clear {
                                    v.latest = None;
                                    v.result_detail = None;
                                    v.storage_error = false;
                                }
                                v.refresh(w, cx);
                                v.info("Deleted from history.");
                            }
                            Err(e) => v.error(e.to_string()),
                        }
                    },
                )
            }
            Cmd::Export => {
                self.expanded = None;
                self.export(w, cx);
            }
            Cmd::RetryActivity => self.refresh(w, cx),
            Cmd::More => {
                self.limit = self.limit.saturating_add(50);
                self.refresh(w, cx);
            }
            Cmd::Month(delta) => {
                let next = if delta == 0 {
                    Some(Local::now().date_naive().with_day(1).unwrap())
                } else if delta > 0 {
                    self.month.checked_add_months(Months::new(1))
                } else {
                    self.month.checked_sub_months(Months::new(1))
                };
                if let Some(next) = next
                    && next <= Local::now().date_naive()
                {
                    self.month = next;
                    self.day = None;
                }
            }
            Cmd::Day(day) => {
                self.day = Some(day);
                self.shell.calendar_focus = Some(day);
            }
            Cmd::AddRule | Cmd::DropRule(_) | Cmd::AddWords | Cmd::DropWord(_) => {
                self.rule_action(cmd, w, cx)?
            }
            Cmd::Model(verb, id) => self.model_action(verb, &id, w, cx)?,
            Cmd::Update(verb) => self.update_action(verb, w, cx)?,
            Cmd::Ask(title, body, cmd) => self.ask(title, body, *cmd, w, cx),
            Cmd::Confirm => {
                if let Some(confirmed) = self.close_confirmation(w, cx) {
                    self.execute(confirmed, w, cx)?;
                }
            }
            Cmd::Cancel => {
                if self.close_confirmation(w, cx).is_some() {
                    return Ok(());
                }
                if self.wizard.sheet {
                    self.wizard_action(setup_flow::Action::CloseSheet, w, cx)?;
                } else if self.shell.mic {
                    self.execute(Cmd::CloseMic, w, cx)?;
                } else if self.shell.correction.take().is_some() {
                    self.put("correction", "", w, cx);
                    self.put("spelling", "", w, cx);
                    self.return_focus(w, cx);
                } else if self.shell.palette {
                    self.shell.palette = false;
                    self.return_focus(w, cx);
                } else if self.shell.drawer {
                    self.shell.drawer = false;
                    self.return_focus(w, cx);
                } else if self.page == Page::Settings {
                    self.go(self.shell.previous.unwrap_or(Page::Home), w, cx);
                } else if self.expanded == Some("history-menu") {
                    self.expanded = None;
                    w.focus(&self.history_menu_focus, cx);
                } else if self.page == Page::History
                    && self.opened.is_some()
                    && self.expanded.is_none()
                {
                    self.opened = None;
                    if let Some(handle) = self.shell.detail_return.take() {
                        w.focus(&handle, cx);
                    }
                } else if self.page == Page::Insights && self.day.is_some() {
                    self.day = None;
                } else {
                    if self.testing {
                        self.end_test();
                    } else if self.phase.busy() || self.phase == Phase::Retry {
                        self.control.send(CaptureAction::Cancel);
                    } else if self.expanded.take().is_none() {
                        self.notice = None;
                        self.opened = None;
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn export_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let surface = if self.page == Page::Settings {
            self.p.bg
        } else {
            self.p.popover
        };
        button(
            self.p,
            cx,
            "export",
            "Export",
            Tone::NeutralOn(surface),
            Cmd::Export,
        )
        .px(px(12.))
        .flex_row_reverse()
        .child(glyph(Icon::Download, 16., self.p.ink))
    }
    fn export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let dir = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(std::path::PathBuf::from)
            .unwrap_or(self.profile.data.clone());
        let choose = cx.prompt_for_new_path(&dir, Some("caelum-history.jsonl"));
        cx.spawn_in(w,async move|weak,cx|{
            let selected=choose.await;
            let _=weak.update_in(cx,|v,w,cx|{
                match selected{
                    Ok(Ok(Some(mut path)))=>{
                        if path.extension().is_none(){path.set_extension("jsonl");}
                        let profile=v.profile.clone();
                        v.busy=Some("Exporting transcripts…");
                        background(w,cx,move||History::open(&profile)?.export(&path, &profile.load()?.desktop),|v,result,_,_|{
                            v.busy=None;
                            match result{
                                Ok(n)=>v.info(format!("Exported {n} dictations. This unencrypted file survives history deletion.")),
                                Err(e)=>v.error(e.to_string())
                            }
                        });
                    }
                    Ok(Ok(None))=>{}
                    _=>v.error("Could not open the file chooser.")
                }
                cx.notify();
            });
        }).detach();
    }
}

fn resize_desktop(w: &mut Window, cx: &mut App) {
    #[cfg(windows)]
    if platform::center_desktop(w) {
        // SetWindowPos sends WM_SIZE synchronously while this handler owns the
        // window. GPUI's resize callback can't borrow it again to sync the viewport.
        w.bounds_changed(cx);
        return;
    }
    #[cfg(target_os = "linux")]
    if platform::center_desktop(w) {
        return;
    }
    // Wayland controls placement. The setup origin does not limit Home's size.
    w.resize(desktop_size(w.display(cx).map(|d| d.visible_bounds().size)));
}

fn desktop_size(available: Option<Size<Pixels>>) -> Size<Pixels> {
    let preferred = size(px(960.), px(720.));
    let area = available.unwrap_or(preferred);
    size(
        preferred.width.min(area.width),
        preferred.height.min(area.height),
    )
}

#[cfg(test)]
mod tests {
    use super::{desktop_size, px, size};

    #[test]
    fn desktop_size_uses_the_full_work_area() {
        assert_eq!(
            desktop_size(Some(size(px(1366.), px(768.)))),
            size(px(960.), px(720.))
        );
        assert_eq!(
            desktop_size(Some(size(px(800.), px(600.)))),
            size(px(800.), px(600.))
        );
    }
}
