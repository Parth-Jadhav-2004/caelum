//! The setup file keeps the historical check numbers. The screen sequence
//! includes an extra welcome page and omits service credentials in local mode.
use super::*;
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Next,
    Back,
    Edit(u8),
    Defer,
    Skip,
    Login,
    Reveal,
    Console,
    Training,
    Privacy,
    Provider,
    CloseSheet,
    CancelCheck,
}
#[derive(Default)]
pub(super) struct Wizard {
    pub step: u8,
    pub login: Option<bool>,
    pub skip: bool,
    pub cleanup: bool,
    pub revealed: bool,
    pub training: bool,
    pub sheet: Option<bool>,
    pub checking: Option<Arc<AtomicBool>>,
    pub saved: Vec<(String, credentials::Storage)>,
}
impl Wizard {
    pub fn resume(progress: &Progress) -> Self {
        let step = if progress.complete {
            0
        } else if progress.checks.contains("practice") {
            5
        } else {
            match progress.stage {
                1 => 2,
                2 => 3,
                3 => 4,
                _ => 0,
            }
        };
        Self {
            step,
            ..Default::default()
        }
    }
}

impl Workspace {
    pub(super) fn local_ready(&self) -> bool {
        self.cfg.stt.engine == "local"
            && self.library.installed.get(&self.cfg.stt.local_model) == Some(&true)
            && self.library.pending.is_none()
    }
    pub(super) fn arm_practice(&self, w: &Window) {
        let local = self.cfg.stt.engine == "local";
        let available = !self.progress.complete
            && self.wizard.step == 4
            && w.is_window_active()
            && !self.hidden
            && self.shortcut.is_ok()
            && self.progress.checks.contains("provider")
            && if local {
                self.local_ready()
            } else {
                self.online_consent
            };
        self.control.send(CaptureAction::ArmPractice(
            available.then_some(!local && self.online_consent),
        ));
    }
    pub(super) fn setup_step(
        &mut self,
        step: u8,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.can_edit()?;
        self.end_edit();
        self.end_test();
        self.expanded = None;
        self.shell.menu = None;
        self.notice = None;
        self.wizard.sheet = None;
        self.wizard.step = step;
        self.reset_scroll();
        self.progress.stage = step.saturating_sub(1).min(3);
        self.profile.save_progress(&self.progress, &self.cfg)?;
        w.focus(&self.focus, cx);
        if step == 2 {
            self.refresh_devices(w, cx);
            self.shell.mic_passed = false;
            self.control.send(CaptureAction::TestMicrophone);
        }
        if step == 3 {
            self.testing = true;
            self.control.send(CaptureAction::TestShortcut(true));
        }
        if step == 4 {
            self.wizard.skip = false;
            self.put("practice", "", w, cx);
            self.progress.checks.remove("practice");
            if self.local_ready() {
                self.checked("provider");
            }
        }
        self.arm_practice(w);
        Ok(())
    }
    pub(super) fn save_setup_changes(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let next = self.draft_values(cx)?;
        platform::validate_hotkey(&self.cfg.app, &next.app)?;
        if self.cfg != next {
            self.store_settings(next, w, cx)?;
        }
        self.draft = self.cfg.clone();
        self.dirty = false;
        Ok(())
    }
    fn start_local_setup(
        &mut self,
        defer: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let language = self.value("language", cx);
        let chosen = if defer {
            None
        } else {
            Some(
                self.selected_model(&language)
                    .context("Choose a model first.")?,
            )
        };
        if let Some(reason) = chosen.and_then(|m| self.model_available(m)) {
            bail!("{reason}")
        }
        self.draft.stt.engine = "local".into();
        self.draft.stt.fallback = "none".into();
        if self.cfg.stt.engine != "local" || defer {
            self.draft.stt.local_model.clear();
        }
        self.save_setup_changes(w, cx)?;
        if let Some(m) = chosen {
            self.library.selected = Some(m.id.clone());
            if self.library.installed.get(&m.id) == Some(&true) {
                self.library.pending = Some(m.id.clone());
                self.try_pending_model(w, cx);
            } else if self.library.active.as_ref().is_some_and(|a| a.id == m.id)
                || self.library.queue.contains(&m.id)
            {
                self.library.pending = Some(m.id.clone());
            } else {
                self.model_action("download-use", &m.id, w, cx)?;
            }
        } else {
            self.library.pending = None;
        }
        self.setup_step(2, w, cx)
    }
    fn close_keys(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.wizard = Wizard::default();
        self.hide_keys(w, cx);
        self.restore(w, cx);
        self.tab = Tab::Speech;
        self.go(Page::Settings, w, cx);
    }
    pub(super) fn hide_keys(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.wizard.revealed = false;
        for key in ["stt-secret", "cleanup-secret"] {
            self.fields[key].update(cx, |s, cx| s.set_masked(true, w, cx));
            self.put(key, "", w, cx);
        }
    }
    fn check_keys(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        ensure!(self.online_consent, "Allow audio processing to continue.");
        let mut cfg = self.draft_values(cx)?;
        if online::needs_consent(&cfg.cleanup) {
            ensure!(self.wizard.training, "Choose whether to allow training.");
            cfg.cleanup.contributor_consent = online::consent_scope(&cfg.cleanup);
        }
        let mut keys = online::TrialKeys::new();
        let key = Zeroizing::new(self.value("stt-secret", cx));
        if !key.is_empty() {
            keys.insert(cfg.stt.key_env.clone(), key);
        }
        if !cfg.cleanup.model.is_empty() && cfg.cleanup.key_env != cfg.stt.key_env {
            let key = Zeroizing::new(self.value("cleanup-secret", cx));
            if !key.is_empty() {
                keys.insert(cfg.cleanup.key_env.clone(), key);
            }
        }
        let names = keys.keys().cloned().collect::<Vec<_>>();
        let stop = Arc::new(AtomicBool::new(false));
        self.wizard.checking = Some(stop.clone());
        self.busy = Some("Checking…");
        self.notice = None;
        let engine = self.engine.clone();
        let candidate = cfg.clone();
        background(
            w,
            cx,
            move || {
                engine.online()?.validate_keys(&candidate, keys, &stop)?;
                Ok(())
            },
            move |v, response, w, cx| {
                let Some(check) = v.wizard.checking.take() else {
                    return;
                };
                v.busy = None;
                if check.load(Ordering::Acquire) {
                    return;
                }
                let result = response.and_then(|()| {
                    v.persist(cfg, w, cx)?;
                    v.hide_keys(w, cx);
                    v.key_info();
                    v.wizard.saved = names
                        .into_iter()
                        .map(|name| {
                            let is_cleanup = name != v.cfg.stt.key_env;
                            (name, v.key_status[usize::from(is_cleanup)])
                        })
                        .collect();
                    if v.shell.manage_keys {
                        v.close_keys(w, cx);
                    } else {
                        v.checked("provider");
                        v.setup_step(2, w, cx)?;
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    v.error(error.to_string());
                }
            },
        );
        Ok(())
    }
    pub(super) fn wizard_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        let step = self.wizard.step;
        let local = self.draft.stt.engine == "local";
        match action {
            CancelCheck => {
                if let Some(stop) = &self.wizard.checking {
                    stop.store(true, Ordering::Release);
                    self.info("Validation cancelled.");
                } else {
                    self.control.send(CaptureAction::Cancel);
                }
            }
            Privacy | Provider => {
                self.save_focus(w, cx);
                let advanced = matches!(action, Provider);
                self.wizard.sheet = Some(advanced);
                if advanced {
                    self.fields["stt-url"].update(cx, |s, cx| {
                        s.focus(w, cx);
                        s.select_all(w, cx);
                    });
                } else {
                    w.focus(&self.overlay[0], cx);
                }
            }
            CloseSheet => {
                if self.wizard.sheet == Some(true) && self.dirty {
                    let cfg = self.draft_values(cx)?;
                    if cfg.stt.key_env != self.cfg.stt.key_env
                        || cfg.stt.base_url != self.cfg.stt.base_url
                    {
                        self.hide_keys(w, cx);
                        self.wizard.cleanup = false;
                    }
                    self.online_consent = false;
                    self.wizard.training = false;
                    self.save_setup_changes(w, cx)?;
                    self.key_info();
                }
                self.shell.menu = None;
                self.wizard.sheet = None;
                self.return_focus(w, cx);
            }
            Login => self.wizard.login = Some(!self.wizard.login.unwrap_or(self.autostart)),
            Reveal => {
                let key = if self.wizard.cleanup {
                    "cleanup-secret"
                } else {
                    "stt-secret"
                };
                self.wizard.revealed = !self.wizard.revealed;
                let masked = !self.wizard.revealed;
                self.fields[key].update(cx, |s, cx| s.set_masked(masked, w, cx));
            }
            Console => cx.open_url("https://console.groq.com/keys"),
            Training => self.wizard.training = !self.wizard.training,
            Back if self.shell.manage_keys => self.close_keys(w, cx),
            Back => {
                if step == 1 {
                    self.hide_keys(w, cx);
                }
                self.setup_step(
                    if step == 2 && local {
                        0
                    } else {
                        step.saturating_sub(1)
                    },
                    w,
                    cx,
                )?;
            }
            Edit(target) => self.setup_step(target, w, cx)?,
            Defer => self.start_local_setup(true, w, cx)?,
            Skip => {
                ensure!(local, "Online setup requires a practice check.");
                self.wizard.skip = true;
                self.setup_step(5, w, cx)?;
            }
            Next => {
                self.can_edit()?;
                match step {
                    0 if local => self.start_local_setup(false, w, cx)?,
                    0 => {
                        self.save_setup_changes(w, cx)?;
                        self.setup_step(1, w, cx)?;
                    }
                    1 => self.check_keys(w, cx)?,
                    2 => {
                        ensure!(
                            self.shell.mic_passed && self.progress.checks.contains("microphone"),
                            "Check the microphone first."
                        );
                        self.setup_step(3, w, cx)?;
                    }
                    3 => {
                        self.save_setup_changes(w, cx)?;
                        if self.shortcut.is_err() && self.native_shortcut() {
                            bail!("Choose an available shortcut.")
                        }
                        self.checked("shortcut");
                        self.setup_step(4, w, cx)?;
                    }
                    4 if self.progress.checks.contains("practice") => self.setup_step(5, w, cx)?,
                    4 => {
                        ensure!(
                            self.progress.checks.contains("provider")
                                && (local && self.local_ready() || !local && self.online_consent),
                            "Review the speech service before recording."
                        );
                        self.areas["practice"].update(cx, |s, cx| s.focus(w, cx));
                        self.control.send(CaptureAction::Practice {
                            allow_upload: !local && self.online_consent,
                        });
                    }
                    5 => {
                        if let Some(login) = self.wizard.login
                            && login != self.autostart
                        {
                            self.busy = Some("Updating login startup…");
                            let profile = self.profile.clone();
                            background(
                                w,
                                cx,
                                move || platform::set_autostart(&profile, login),
                                move |v, r, w, cx| {
                                    v.busy = None;
                                    if let Err(e) = r.and_then(|()| {
                                        v.autostart = login;
                                        v.complete(v.wizard.skip, w, cx)
                                    }) {
                                        v.error(e.to_string());
                                    }
                                },
                            );
                        } else {
                            self.complete(self.wizard.skip, w, cx)?;
                        }
                    }
                    _ => bail!("Unknown setup step."),
                }
            }
        }
        Ok(())
    }
}
