//! Only an update returned by the signature and channel verifier may be
//! shown as available. Queued files are verified again before use.
use super::*;

#[derive(Clone)]
pub(super) enum Action {
    Check,
    Download,
    Prompt,
    Install(String),
    Discard,
}

const INSTALL: &str = if cfg!(windows) {
    "Open installer"
} else {
    "Update & restart"
};

pub(super) enum Check {
    Startup,
    Settings,
    Channel,
    PendingOnly,
}

impl Check {
    fn policy(self, check_updates: bool, auto_install: bool) -> (bool, bool) {
        let online = check_updates || auto_install;
        match self {
            Self::Startup => (online, auto_install),
            Self::Channel => (true, false),
            Self::Settings => (online, false),
            Self::PendingOnly => (false, false),
        }
    }
}

enum ResultState {
    Checked(Box<Option<updates::Update>>, bool),
    Installed(Arc<()>),
    Discarded,
}

impl Workspace {
    pub(super) fn release_row(&self, page: Div, cx: &Context<Self>) -> Div {
        let p = self.p;
        let supported = updates::supported() && !self.profile.isolated;
        let detail = match (&self.update, self.pending) {
            (Some(update), _) if update.rollback => {
                format!("Switch to Stable {} (older version)", update.version)
            }
            (Some(update), true) => format!("Caelum {} is queued.", update.version),
            (None, true) => "Discard the unverified download to check again.".into(),
            (Some(update), false) => format!("Version {} available", update.version),
            _ if !updates::supported() => {
                "Caelum cannot install updates in this development build.".into()
            }
            _ => "Caelum verifies updates against a signed release manifest.".into(),
        };
        let can_check = supported
            && !self.dirty
            && self.busy.is_none()
            && (!self.pending || self.update.is_some());
        let (label, action) = if self.pending || self.update.is_some() {
            (INSTALL, Action::Prompt)
        } else {
            ("Check updates", Action::Check)
        };
        let buttons = hstack()
            .gap(px(8.))
            .min_w_0()
            .flex_wrap()
            .child(InlineButton::icon(
                p,
                cx,
                "check-updates",
                label,
                if can_check {
                    Tone::Neutral
                } else {
                    Tone::DisabledOutline(p.bg)
                },
                Icon::RefreshCw,
                Cmd::Update(action),
            ))
            .child(InlineButton::plain(
                button(
                    p,
                    cx,
                    "releases",
                    "View releases",
                    Tone::Quiet,
                    Cmd::Releases,
                ),
                "View releases",
            ))
            .when(self.pending, |v| {
                v.child(InlineButton::plain(
                    button(
                        p,
                        cx,
                        "discard-update",
                        "Discard",
                        Tone::QuietOn(p.bg),
                        Cmd::Update(Action::Discard),
                    ),
                    "Discard",
                ))
            });
        page.child(self.setting(
            &format!("Caelum {}", updates::embedded_version()),
            &detail,
            buttons,
            false,
        ))
    }

    pub(super) fn reset_updates(&mut self) {
        self.update_request += 1;
        self.update = None;
        self.pending = false;
        self.feedback.update_dismissed = false;
    }

    fn receive_update(&mut self, update: Option<updates::Update>, queued: bool) {
        let changed = self.update.as_ref().map(|u| &u.version)
            != update.as_ref().map(|u| &u.version)
            || self.pending != queued;
        self.pending = queued;
        self.update = update;
        if changed {
            self.feedback.update_dismissed = false;
        }
    }

    fn unverified_package(&mut self) {
        let pending = self.profile.data.join("updates/pending").exists();
        self.receive_update(None, pending);
        if pending {
            self.error("The queued installer could not be verified. Discard it in Settings.");
        }
    }

    pub(super) fn check_pending(&mut self, check: Check, w: &mut Window, cx: &mut Context<Self>) {
        if !updates::supported() || self.profile.isolated {
            return;
        }
        let switching = matches!(check, Check::Channel);
        let (online, install_on_startup) = check.policy(
            self.cfg.desktop.check_updates,
            self.cfg.desktop.auto_install,
        );
        let profile = self.profile.clone();
        let channel = self.cfg.desktop.update_channel.clone();
        self.update_request += 1;
        let request = self.update_request;
        background(
            w,
            cx,
            move || discover(&profile, &channel, online),
            move |v, result, w, cx| {
                if request != v.update_request {
                    return;
                }
                match result {
                    Ok((update, pending)) => {
                        v.receive_update(update, pending);
                        if install_on_startup
                            && v.cfg.desktop.auto_install
                            && v.progress.complete
                            && v.phase == Phase::Idle
                            && v.busy.is_none()
                            && !v.dirty
                            && let Some(update) = &v.update
                            && !update.rollback
                        {
                            v.dispatch(Cmd::Update(Action::Install(update.version.clone())), w, cx);
                        }
                    }
                    Err(error) if switching => {
                        v.unverified_package();
                        if !v.pending {
                            v.error(error.to_string());
                        }
                    }
                    Err(_) => v.unverified_package(),
                }
            },
        );
    }

    pub(super) fn update_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.can_edit()?;
        ensure!(
            updates::supported() && !self.profile.isolated,
            "Updates are disabled for this build or profile."
        );
        ensure!(!self.dirty, "Save your channel selection before checking.");
        if matches!(action, Action::Prompt) {
            let update = self.update.as_ref().context("Check for updates first.")?;
            let version = update.version.clone();
            let (title, body) = if cfg!(windows) {
                (
                    format!("Open the Caelum {version} installer?"),
                    "Finish dictation first. Caelum checks the installer against the signed release manifest, then opens it and closes the app. The installer is not Authenticode-signed, so Windows SmartScreen may prompt you. If you cancel, reopen Caelum to retry in Settings.",
                )
            } else {
                (
                    format!("Install Caelum {version}?"),
                    "Caelum verifies the package against the signed release manifest. Administrator authorization is required. Finish dictation first. Settings and history are preserved.",
                )
            };
            let title = if update.rollback {
                format!("Switch to older Stable version {version}?")
            } else {
                title
            };
            self.ask(title, body, Cmd::Update(Action::Install(version)), w, cx);
            return Ok(());
        }
        let checking = matches!(&action, Action::Check | Action::Download);
        let downloading = matches!(&action, Action::Download);
        let profile = self.profile.clone();
        let channel = self.cfg.desktop.update_channel.clone();
        let control = self.control.clone();
        self.busy = Some(match &action {
            Action::Check => "Checking for updates…",
            Action::Download => "Checking and downloading update…",
            Action::Install(_) => "Verifying installer…",
            Action::Discard => "Discarding installer…",
            Action::Prompt => unreachable!(),
        });
        self.update_request += 1;
        let request = self.update_request;
        self.notice = None;
        background(
            w,
            cx,
            move || match action {
                Action::Check | Action::Download => {
                    let (update, pending) = discover(&profile, &channel, true)?;
                    if downloading
                        && !pending
                        && let Some(available) = &update
                    {
                        let queued = updates::stage(&profile, &channel, available)?;
                        return Ok(ResultState::Checked(Box::new(Some(queued)), true));
                    }
                    Ok(ResultState::Checked(Box::new(update), pending))
                }
                Action::Discard => {
                    updates::discard(&profile)?;
                    Ok(ResultState::Discarded)
                }
                Action::Install(version) => {
                    let (update, queued) = discover(&profile, &channel, true)?;
                    let update = update
                        .filter(|u| u.version == version)
                        .context("The available version changed. Check for updates again.")?;
                    if !queued {
                        updates::stage(&profile, &channel, &update)?;
                    }
                    let ticket = control.reserve_installer()?;
                    updates::apply(&profile, &channel, &version)?;
                    Ok(ResultState::Installed(ticket))
                }
                Action::Prompt => unreachable!(),
            },
            move |v, result, w, cx| {
                v.busy = None;
                if request != v.update_request {
                    return;
                }
                match result {
                    Ok(ResultState::Checked(update, pending)) => {
                        if update.is_none() {
                            v.info("You’re up to date.");
                        }
                        v.receive_update(*update, pending);
                    }
                    Ok(ResultState::Discarded) => {
                        v.reset_updates();
                        v.info("Update removed.");
                    }
                    Ok(ResultState::Installed(ticket)) => {
                        v.install_ticket = Some(ticket);
                        #[cfg(target_os = "linux")]
                        RESTART.store(true, Ordering::Release);
                        v.control.send(CaptureAction::Quit);
                    }
                    Err(error) => {
                        if checking {
                            v.receive_update(None, v.profile.data.join("updates/pending").exists());
                        }
                        v.error(error.to_string());
                        if v.profile.data.join("updates/pending").exists() {
                            v.check_pending(Check::PendingOnly, w, cx);
                        }
                    }
                }
            },
        );
        Ok(())
    }
}

fn discover(
    profile: &Profile,
    channel: &str,
    check: bool,
) -> Result<(Option<updates::Update>, bool)> {
    if let Some(queued) = updates::pending(profile, channel)? {
        return Ok((Some(queued), true));
    }
    Ok((
        if check {
            updates::check(channel)?
        } else {
            None
        },
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::Check;

    #[test]
    fn only_startup_can_auto_install() {
        for check_updates in [false, true] {
            for auto in [false, true] {
                assert_eq!(Check::Channel.policy(check_updates, auto), (true, false));
            }
            assert_eq!(Check::Startup.policy(check_updates, true), (true, true));
            assert_eq!(Check::Settings.policy(check_updates, true), (true, false));
            assert_eq!(
                Check::PendingOnly.policy(check_updates, true),
                (false, false)
            );
            assert_eq!(
                Check::Startup.policy(check_updates, false),
                (check_updates, false)
            );
        }
    }
}
