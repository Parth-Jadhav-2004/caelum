//! The tray and the main window share the session. A change in presentation
//! updates its native menu without re-registering shortcuts or meter events.
use super::{Action, Phase};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Brand,
    Recording,
    Paused,
    Error,
}

impl Mark {
    pub fn rgba(self) -> [u8; 32 * 32 * 4] {
        if self == Self::Brand {
            return *include_bytes!("../../assets/icons/tray.rgba");
        }
        let mut pixels = [0; 32 * 32 * 4];
        for y in 4usize..28 {
            for x in 4usize..28 {
                let ink = match self {
                    Self::Brand => false,
                    Self::Error => {
                        (14..18).contains(&x) && ((6..19).contains(&y) || (23..26).contains(&y))
                    }
                    Self::Paused => {
                        ((9..13).contains(&x) || (19..23).contains(&x)) && (7..25).contains(&y)
                    }
                    Self::Recording => {
                        let height = [6, 12, 20, 12, 6][(x - 4) / 5];
                        x % 5 < 2 && y.abs_diff(16) < height / 2
                    }
                };
                if ink {
                    let i = (y * 32 + x) * 4;
                    pixels[i..i + 4].copy_from_slice(if self == Self::Error {
                        &[242, 85, 90, 255]
                    } else {
                        &[237, 237, 239, 255]
                    });
                }
            }
        }
        pixels
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TrayState {
    pub title: &'static str,
    pub mark: Mark,
    pub running: bool,
    paused: bool,
    start: bool,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            title: "Connecting…",
            mark: Mark::Brand,
            running: false,
            paused: false,
            start: false,
        }
    }
}
impl TrayState {
    pub fn new(
        phase: Phase,
        configured: bool,
        loading: bool,
        idle_title: &'static str,
        error: bool,
    ) -> Self {
        let running = configured && phase != Phase::Stopped;
        if !running {
            return Self {
                title: "Stopped",
                ..Default::default()
            };
        }
        let (title, mark) = match phase {
            Phase::Starting => ("Starting microphone", Mark::Recording),
            Phase::Listening => ("Recording", Mark::Recording),
            Phase::Processing | Phase::Refining => ("Processing", Mark::Brand),
            Phase::WaitingForFocus => ("Return to original field", Mark::Brand),
            Phase::Paused => ("Paused", Mark::Paused),
            Phase::Idle if loading => ("Loading speech model", Mark::Brand),
            _ => (idle_title, if error { Mark::Error } else { Mark::Brand }),
        };
        Self {
            title,
            mark,
            running,
            paused: phase == Phase::Paused,
            start: phase == Phase::Idle && !loading,
        }
    }

    pub fn tooltip(self) -> String {
        format!("Caelum · {}", self.title)
    }

    pub fn items(self, hotkey: &str) -> [(String, Option<Action>); 6] {
        let line = if self.running && !hotkey.is_empty() {
            format!("{} – {hotkey}", self.title)
        } else {
            self.title.to_owned()
        };
        [
            (line, None),
            (
                "Start dictation".into(),
                self.start.then_some(Action::Start),
            ),
            if self.paused {
                ("Resume dictation".into(), Some(Action::Resume))
            } else {
                (
                    "Pause dictation".into(),
                    self.running.then_some(Action::Pause),
                )
            },
            ("Open Caelum".into(), Some(Action::Open)),
            ("Settings…".into(), Some(Action::Settings)),
            ("Quit Caelum".into(), Some(Action::Quit)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_items_have_the_original_order_and_use_the_session_commands() {
        let state = TrayState::new(Phase::Idle, true, false, "Ready · Online", false);
        let items = state.items("CTRL + SUPER");
        assert_eq!(
            items.each_ref().map(|v| v.0.as_str()),
            [
                "Ready · Online – CTRL + SUPER",
                "Start dictation",
                "Pause dictation",
                "Open Caelum",
                "Settings…",
                "Quit Caelum"
            ]
        );
        assert!(matches!(
            items.map(|v| v.1),
            [
                None,
                Some(Action::Start),
                Some(Action::Pause),
                Some(Action::Open),
                Some(Action::Settings),
                Some(Action::Quit)
            ]
        ));
        for phase in [
            Phase::Starting,
            Phase::Listening,
            Phase::Processing,
            Phase::Refining,
            Phase::Retry,
            Phase::Paused,
        ] {
            let items = TrayState::new(phase, true, false, "", true).items("CTRL");
            assert!(items[1].1.is_none());
            assert!(items[2].1.is_some());
            if phase == Phase::Paused {
                assert_eq!(items[2].0, "Resume dictation");
                assert!(matches!(items[2].1, Some(Action::Resume)));
            }
        }
        for state in [
            TrayState::new(Phase::Idle, false, false, "", false),
            TrayState::new(Phase::Stopped, true, false, "", false),
        ] {
            let items = state.items("CTRL");
            assert_eq!(items[0].0, "Stopped");
            assert!(items[..3].iter().all(|item| item.1.is_none()));
        }
        assert!(
            TrayState::new(Phase::Idle, true, true, "", false).items("")[1]
                .1
                .is_none()
        );
        assert!(
            TrayState::new(Phase::Idle, true, false, "Recording failed", true).items("")[1]
                .1
                .is_some()
        );
    }

    #[test]
    fn retry_keeps_the_reason_visible_and_disables_tray_start() {
        let reason = "Not enough memory for speech model";
        let state = TrayState::new(Phase::Retry, true, false, reason, true);
        assert_eq!(state.title, reason);
        assert_eq!(state.mark, Mark::Error);
        assert!(!state.start);
    }

    #[test]
    fn artwork_changes_shape_for_recording_pause_and_failures_only() {
        assert_eq!(
            &Mark::Brand.rgba(),
            include_bytes!("../../assets/icons/tray.rgba")
        );
        assert_eq!(
            TrayState::new(Phase::Processing, true, false, "", false).mark,
            Mark::Brand
        );
        assert_eq!(
            TrayState::new(Phase::Retry, true, false, "", false).mark,
            Mark::Brand
        );
        for (phase, mark, ink, count) in [
            (Phase::Starting, Mark::Recording, [237, 237, 239, 255], 102),
            (Phase::Listening, Mark::Recording, [237, 237, 239, 255], 102),
            (Phase::Paused, Mark::Paused, [237, 237, 239, 255], 144),
            (Phase::Retry, Mark::Error, [242, 85, 90, 255], 64),
        ] {
            assert_eq!(TrayState::new(phase, true, false, "", true).mark, mark);
            assert_eq!(
                mark.rgba()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| **p == ink)
                    .count(),
                count
            );
        }
    }
}
