//! Resume from verified checks, including profiles from provider-first setup.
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
    Provider,
    CloseSheet,
    CancelCheck,
}
#[derive(Default)]
pub(super) struct Wizard {
    pub card_hover: [setup::CardHover; 2],
    pub step: u8,
    pub login: Option<bool>,
    pub skip: bool,
    pub cleanup: bool,
    pub revealed: bool,
    pub training: bool,
    pub sheet: bool,
    pub checking: Option<Arc<AtomicBool>>,
    pub saved: Vec<(String, credentials::Storage)>,
}
impl Wizard {
    pub fn resume(progress: &Progress) -> Self {
        let step = if progress.complete || !progress.checks.contains("microphone") {
            0
        } else if progress.checks.contains("practice") && progress.checks.contains("provider") {
            4
        } else if progress.stage >= 2 {
            2
        } else {
            1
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
            && self.wizard.step == 3
            && w.is_window_active()
            && !self.hidden
            && self.shortcut.is_ok()
            && self.progress.checks.contains("provider")
            && if local {
                self.local_ready()
            } else {
                self.provider_checked
            };
        self.control.send(CaptureAction::ArmPractice(
            available.then_some(!local && self.provider_checked),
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
        self.wizard.sheet = false;
        self.wizard.step = step;
        self.wizard.card_hover = Default::default();
        self.reset_scroll();
        if step == 0 {
            self.progress.checks.remove("microphone");
            self.shell.mic_passed = false;
            self.refresh_devices(w, cx);
        }
        if step < 4 {
            self.progress.checks.remove("practice");
        }
        self.progress.stage = step.min(3);
        self.profile.save_progress(&self.progress, &self.cfg)?;
        w.focus(&self.focus, cx);
        if step == 3 {
            self.wizard.skip = false;
            self.put("practice", "", w, cx);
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
                self.library
                    .select_installed(&self.profile, &self.cfg.stt, &m.id)?;
                self.try_pending_model(w, cx);
            } else if self.library.active.as_ref().is_some_and(|a| a.id == m.id)
                || self.library.queue.contains(&m.id)
            {
                self.queue_selection(Some(&m.id))?;
            } else {
                self.model_action("download", &m.id, w, cx)?;
            }
        } else {
            self.queue_selection(None)?;
        }
        self.setup_step(3, w, cx)
    }
    fn close_keys(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.wizard = Wizard::default();
        self.hide_keys(w, cx);
        self.restore(w, cx);
        self.go(Page::Models, w, cx);
    }
    pub(super) fn hide_keys(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.wizard.revealed = false;
        for key in ["stt-secret", "cleanup-secret"] {
            self.fields[key].update(cx, |s, cx| s.set_masked(true, w, cx));
            self.put(key, "", w, cx);
        }
    }
    fn check_keys(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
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
                    v.provider_checked = true;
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
                        v.setup_step(3, w, cx)?;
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
        let local = !self.shell.manage_keys && self.draft.stt.engine == "local";
        match action {
            CancelCheck => {
                if let Some(stop) = &self.wizard.checking {
                    stop.store(true, Ordering::Release);
                    self.info("Validation cancelled.");
                } else {
                    self.control.send(CaptureAction::Cancel);
                }
            }
            Provider => {
                self.save_focus(w, cx);
                self.wizard.sheet = true;
                self.fields["stt-url"].update(cx, |s, cx| {
                    s.focus(w, cx);
                    s.select_all(w, cx);
                });
            }
            CloseSheet => {
                if self.wizard.sheet && self.dirty {
                    // Keep provider edits in the draft until the key check succeeds.
                    self.hide_keys(w, cx);
                    self.wizard.cleanup = false;
                    self.provider_checked = false;
                    self.wizard.training = false;
                }
                self.shell.menu = None;
                self.wizard.sheet = false;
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
            Console => match settings::provider_id(&self.value("stt-url", cx)) {
                "groq" => cx.open_url("https://console.groq.com/keys"),
                "openrouter" => cx.open_url("https://openrouter.ai/settings/keys"),
                "openai" => cx.open_url("https://platform.openai.com/api-keys"),
                _ => (),
            },
            Training => self.wizard.training = !self.wizard.training,
            Back if self.shell.manage_keys => self.close_keys(w, cx),
            Back => {
                if step == 2 && !local {
                    self.hide_keys(w, cx);
                }
                if step <= 2 && self.dirty {
                    self.restore(w, cx);
                }
                self.setup_step(step.saturating_sub(1), w, cx)?;
            }
            Edit(target) => self.setup_step(target, w, cx)?,
            Defer => self.start_local_setup(true, w, cx)?,
            Skip => {
                ensure!(local, "Cloud setup requires a practice check.");
                self.wizard.skip = true;
                self.setup_step(4, w, cx)?;
            }
            Next => {
                self.can_edit()?;
                match step {
                    0 => {
                        ensure!(
                            self.shell.mic_passed && self.progress.checks.contains("microphone"),
                            "Check the microphone first."
                        );
                        self.setup_step(1, w, cx)?;
                    }
                    1 => {
                        self.save_setup_changes(w, cx)?;
                        self.setup_step(2, w, cx)?;
                    }
                    2 if local => self.start_local_setup(false, w, cx)?,
                    2 => self.check_keys(w, cx)?,
                    3 if self.progress.checks.contains("practice") => self.setup_step(4, w, cx)?,
                    3 => {
                        ensure!(
                            self.progress.checks.contains("provider")
                                && (local && self.local_ready() || !local && self.provider_checked),
                            "Review the speech service before recording."
                        );
                        self.areas["practice"].update(cx, |s, cx| s.focus(w, cx));
                        self.control.send(CaptureAction::Practice {
                            allow_upload: !local && self.provider_checked,
                        });
                    }
                    4 => {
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

#[cfg(test)]
mod tests {
    use super::{Config, Progress, Wizard};

    #[test]
    fn resume_requires_microphone_before_category_and_rechecks_provider_before_practice() {
        let mut p = Progress::default();
        p.stage = 3;
        p.checked("provider");
        assert_eq!(Wizard::resume(&p).step, 0);
        p.checked("microphone");
        p.stage = 1;
        assert_eq!(Wizard::resume(&p).step, 1);
        p.stage = 3;
        assert_eq!(Wizard::resume(&p).step, 2);
        p.checked("practice");
        assert_eq!(Wizard::resume(&p).step, 4);
        assert!(p.finish(&Config::default(), false).is_ok());
    }
}
