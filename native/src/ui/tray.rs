//! Native tray updates are independent of painting the main window, which
//! may be hidden. Only post an update if the menu, icon or tooltip changed.
use super::*;

// Home and the native tray describe the same completed dictation, including
// which engine handled fallback and whether the original input received it.
pub(super) fn outcome(entry: &Entry, fallback: bool) -> (&'static str, &'static str) {
    if entry.copied != 0 {
        (
            "Text wasn’t inserted",
            "The original input couldn’t accept the text. You can view the transcript on Home.",
        )
    } else if fallback && entry.engine == "local" {
        (
            "Done · used this computer",
            "Your local model transcribed the recording after an online attempt.",
        )
    } else if fallback {
        (
            "Done · used Online",
            "This dictation used your online provider.",
        )
    } else if entry.refined == 0 {
        (
            "Done · unrefined",
            "Transcription was sent to the original application.",
        )
    } else {
        ("Done", "Refined text was sent to the original application.")
    }
}

impl Workspace {
    pub(super) fn sync_tray(&mut self) {
        let (title, error) = self.tray_title();
        let state = platform::TrayState::new(
            self.phase,
            self.progress.complete && self.invalid.is_none(),
            self.library.loading.is_some(),
            title,
            error,
        );
        if self.tray_state != Some(state) {
            self.host.tray(state);
            self.tray_state = Some(state);
        }
    }

    // A cold start is different from an idle timeout. Keep actionable
    // outcomes (especially a recovered transcript) ahead of engine status.
    pub(super) fn model_resting(&self) -> bool {
        let stt = &self.cfg.stt;
        self.phase == Phase::Idle
            && stt.engine == "local"
            && self.library.loading.is_none()
            && self.library.installed.get(&stt.local_model) == Some(&true)
            && !matches!(self.tray_notice, Some((_, true)))
            && self
                .latest
                .as_ref()
                .is_none_or(|entry| entry.copied == 0 && !self.last_fallback)
            && self.engine.local.released(&stt.local_model)
    }

    fn tray_title(&self) -> (&'static str, bool) {
        if self.model_resting() && self.library.pending.is_none() {
            return ("Model resting", false);
        }
        if let Some(notice) = self.tray_notice {
            return notice;
        }
        if self.phase == Phase::Retry {
            return ("Awaiting retry", true);
        }
        let stt = &self.cfg.stt;
        let selected = self.library.pending.as_ref().unwrap_or(&stt.local_model);
        if let Some(job) = &self.library.active
            && job.id == *selected
        {
            return (
                match job.progress.status {
                    "Verifying" => "Checking speech model",
                    "Installing" | "Unpacking" => "Installing speech model",
                    "Starting" => "Download queued",
                    _ => "Downloading speech model",
                },
                false,
            );
        }
        if self.library.queue.contains(selected) {
            return ("Download queued", false);
        }
        if let Some(entry) = &self.latest {
            return (outcome(entry, self.last_fallback).0, false);
        }
        if stt.engine != "local" {
            return ("Ready · Online", false);
        }
        let title = if stt.local_model.is_empty()
            || self.library.installed.get(&stt.local_model) != Some(&true)
        {
            "Speech model needs attention"
        } else {
            "Ready · On this computer"
        };
        (title, false)
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, outcome};

    #[test]
    fn recovery_precedes_fallback_and_reports_the_engine_actually_used() {
        let mut result = Entry {
            copied: 1,
            engine: "online".into(),
            ..Default::default()
        };
        assert_eq!(outcome(&result, true).0, "Text wasn’t inserted");
        assert!(outcome(&result, false).1.contains("view the transcript"));
        result.copied = 0;
        assert_eq!(outcome(&result, true).0, "Done · used Online");
        result.engine = "local".into();
        assert_eq!(outcome(&result, true).0, "Done · used this computer");
        assert_eq!(outcome(&result, false).0, "Done · unrefined");
        result.refined = 1;
        assert_eq!(outcome(&result, false).0, "Done");
    }
}
