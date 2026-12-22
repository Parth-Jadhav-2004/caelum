//! The original file is verified and saved before resetting. Keep the backup
//! location available until the user explicitly continues into setup.
use super::*;
use std::path::PathBuf;
use unicode_segmentation::UnicodeSegmentation;

const WIDTH: f32 = 512.;
const PAD: f32 = 32.;

// Like break-all on the original recovery screen, allow breaks inside
// paths and identifiers. Shape complete runs so kerning and fallback faces
// count. Bound the search to the current line, even for very long paths.
fn break_all(value: &str, fits: impl Fn(&str) -> bool) -> String {
    let mut output = String::with_capacity(value.len());
    for (i, line) in value.split('\n').enumerate() {
        if i > 0 {
            output.push('\n');
        }
        let ends: Vec<_> = line
            .grapheme_indices(true)
            .map(|(i, g)| i + g.len())
            .collect();
        let mut rest = ends.as_slice();
        let mut start = 0;
        while !rest.is_empty() {
            // Search only as far as the first line that won't fit.
            let fits_prefix = |&end: &usize| fits(&line[start..end]);
            let mut count = 1;
            while count < rest.len() && fits_prefix(&rest[count]) {
                count = (count * 2).min(rest.len());
            }
            let used = rest[..count].partition_point(fits_prefix).max(1);
            let end = rest[used - 1];
            if start > 0 {
                output.push('\n');
            }
            output.push_str(&line[start..end]);
            start = end;
            rest = &rest[used..];
        }
    }
    output
}

pub(super) struct Recovery {
    message: String,
    backup: Option<PathBuf>,
    failure: Option<String>,
}
impl Recovery {
    pub(super) fn new(error: &anyhow::Error) -> Self {
        Self {
            message: error.to_string(),
            backup: None,
            failure: None,
        }
    }

    pub(super) fn reset(&mut self, profile: &Profile) {
        if self.backup.is_some() {
            return;
        }
        match profile.reset_invalid() {
            Ok(backup) => {
                self.backup = Some(backup);
                self.failure = None;
            }
            Err(error) => self.failure = Some(error.to_string()),
        }
    }

    pub(super) fn retry_failed(&mut self, error: anyhow::Error) {
        if self.backup.is_some() {
            self.failure = Some(error.to_string());
        } else {
            *self = Self::new(&error);
        }
    }

    pub(super) fn view(
        &self,
        v: &Workspace,
        window: &Window,
        cx: &Context<Workspace>,
    ) -> Stateful<Div> {
        let p = v.p;
        let title = if self.backup.is_some() {
            "Settings reset"
        } else {
            "Caelum couldn’t read your settings."
        };
        let paragraph = |value: String| {
            text(value, 14., p.ink)
                .line_height(px(21.))
                .w_full()
                .flex_shrink_0()
        };
        let width = window.viewport_size().width.min(px(WIDTH)) - px(2. * PAD);
        let wrapped = |s: &str| {
            paragraph(break_all(s, |run| {
                home::inline_width(window, run, 14., FontWeight::NORMAL) <= width
            }))
            .whitespace_nowrap()
        };
        let mut content = vstack()
            .items_start()
            .max_w(px(WIDTH))
            .w_full()
            .flex_shrink_0()
            .p(px(PAD))
            .gap(px(20.))
            .child(
                shell::heading(title, p)
                    .w_full()
                    .font_weight(FontWeight::MEDIUM),
            );
        let actions = if let Some(path) = &self.backup {
            let status = format!(
                "Your original settings are backed up at {}.",
                path.display()
            );
            content = content.child(
                wrapped(&status)
                    .id("backup")
                    .role(Role::Status)
                    .aria_label(status),
            );
            hstack().child(InlineButton::plain(
                button(
                    p,
                    cx,
                    "continue-setup",
                    "Continue to setup",
                    Tone::Primary,
                    Cmd::Reload,
                )
                .track_focus(&v.overlay[0]),
                "Continue to setup",
            ))
        } else {
            content = content.child(wrapped(&self.message))
                .child(paragraph("Edit the file and retry, or back it up and start setup again with default settings.".into()));
            hstack()
                .flex_wrap()
                .gap(px(4.))
                .child(InlineButton::plain(
                    button(
                        p,
                        cx,
                        "reload",
                        "Retry connection",
                        Tone::Primary,
                        Cmd::Reload,
                    ),
                    "Retry connection",
                ))
                .child(InlineButton::outlined(
                    button(
                        p,
                        cx,
                        "reset",
                        "Back up and reset settings",
                        Tone::NeutralOn(p.bg),
                        Cmd::Reset,
                    ),
                    "Back up and reset settings",
                ))
        };
        if let Some(error) = &self.failure {
            content = content.child(
                wrapped(error)
                    .id("reset-error")
                    .role(Role::Alert)
                    .aria_label(error.clone()),
            );
        }
        vstack()
            .id("recovery")
            .role(Role::Main)
            .size_full()
            .overflow_y_scroll()
            .focus_viewport(&v.shell.scroll)
            .items_center()
            .child(content.child(actions.flex_shrink_0()))
    }

    pub(super) fn complete(&self) -> bool {
        self.backup.is_some()
    }
}
#[cfg(test)]
mod tests {
    use super::{Profile, Recovery, break_all};
    use unicode_segmentation::UnicodeSegmentation;

    #[test]
    fn recovery_paths_wrap_without_splitting_graphemes() {
        let path = r"Keep C:\dir\very-long-name.";
        let text = break_all(path, |s| s.graphemes(true).count() <= 8);
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [r"Keep C:\", r"dir\very", "-long-na", "me."]
        );
        let clusters = "A\u{301}👨‍👩‍👧‍👧Z\n\né";
        assert_eq!(break_all(clusters, |_| false), "A\u{301}\n👨‍👩‍👧‍👧\nZ\n\né");
        assert_eq!(break_all(clusters, |_| true), clusters);
    }
    #[test]
    fn retry_replaces_the_error_and_reset_preserves_the_verified_path() {
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile::open(Some(dir.path().to_owned())).unwrap();
        let path = profile.config.join("config.toml");
        let original = b"[app\n";
        crate::profile::write_private(&path, original).unwrap();
        let mut state = Recovery::new(&profile.load().unwrap_err());
        state.retry_failed(profile.load().unwrap_err());
        assert!(state.failure.is_none());
        state.reset(&profile);
        let backup = state.backup.clone().unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        assert!(profile.load().is_ok());
        state.retry_failed(anyhow::anyhow!("Cannot read the new settings"));
        state.reset(&profile);
        assert_eq!(state.backup, Some(backup));
        assert!(state.failure.is_some());
    }
}
