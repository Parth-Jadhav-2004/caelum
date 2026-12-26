//! GPUI owns presentation and the editable draft. Engine and desktop events
//! arrive on the foreground dispatcher without a poll timer or JSON bridge.
use crate::{
    audio::{self, Level},
    config::{Config, Microphone},
    credentials,
    history::{Entry, History, Summary},
    models, online, platform,
    profile::{Profile, Progress},
    quality,
    session::{self, Action as CaptureAction, Event, Kind, Phase},
    speech::Engine,
    updates,
};
use anyhow::{Context as _, Result, bail, ensure};
use chrono::{Datelike, Days, Local, Months, NaiveDate};
use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
};
use gpui_kit_assets::IconName as Icon;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
const MODEL_CHECK: &str = "Checking files for this model…";
const PROVIDER_CHECK: &str = "Checking your provider…";
mod recovery;
mod release;
#[cfg(target_os = "linux")]
static RESTART: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
pub fn restart_requested() -> bool {
    RESTART.swap(false, Ordering::AcqRel)
}
mod shell;
mod style;
use shell::Shell;
mod home;
mod icons;
mod pill;
use pill::Pill;
pub use pill::demo;
mod actions;
mod activity;
mod controls;
mod dictionary;
mod feedback;
mod fields;
mod insights;
mod model_menu;
mod model_picker;
mod model_preview;
mod models_view;
mod scroll;
use scroll::{FocusTarget, FocusViewport};
mod settings;
mod setup;
mod setup_flow;
mod tray;
use style::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Insights,
    History,
    Dictionary,
    Models,
    Settings,
}
impl Page {
    fn can_copy_transcript(self) -> bool {
        self == Self::History
    }

    fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Insights => "Insights",
            Self::History => "History",
            Self::Dictionary => "Vocabulary",
            Self::Models => "Models",
            Self::Settings => "Settings",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Home => Icon::House,
            Self::Insights => Icon::ChartNoAxesColumn,
            Self::History => Icon::Clock3,
            Self::Dictionary => Icon::BookOpen,
            Self::Models => Icon::Cpu,
            Self::Settings => Icon::Settings,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Shortcuts,
    Application,
    Appearance,
    Advanced,
    Updates,
    About,
}
impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Shortcuts => "Shortcuts",
            Self::Application => "Application",
            Self::Appearance => "Appearance",
            Self::Advanced => "Advanced",
            Self::Updates => "System",
            Self::About => "About",
        }
    }
}

#[derive(Clone)]
enum Cmd {
    Page(Page),
    Tab(Tab),
    Sidebar,
    Help,
    Palette,
    ManageKeys,
    SaveCorrection,
    Dismiss,
    Feedback(feedback::Action),
    Releases,
    Control(CaptureAction),
    Choose(&'static str, String),
    Toggle(&'static str),
    Expand(&'static str),
    Verify,
    RemoveKey(bool),
    Consent,
    TestMic,
    Wizard(setup_flow::Action),
    Reset,
    Reload,
    Startup,
    Launcher,
    CopyTranscript(String),
    View(String),
    Correct(String),
    Delete(Option<String>),
    Export,
    More,
    RetryActivity,
    Month(i32),
    Day(NaiveDate),
    AddRule,
    DropRule(String),
    AddWords,
    DropWord(usize),
    Menu(controls::Menu),
    ListenShortcut,
    ListenAlternate,
    OpenMic,
    CloseMic,
    Model(&'static str, String),
    Update(release::Action),
    Ask(&'static str, &'static str, Box<Cmd>),
    Confirm,
    Cancel,
}
struct Pending {
    focus: [FocusHandle; 2],
    return_to: FocusHandle,
    title: SharedString,
    body: SharedString,
    cmd: Cmd,
}
struct Transfer {
    id: String,
    stop: Arc<AtomicBool>,
    cancel: bool,
    progress: models::Download,
    from: f32,
    updated: std::time::Instant,
}
#[derive(Default)]
struct Library {
    refresh_id: u64,
    installed: BTreeMap<String, bool>,
    needs_check: BTreeSet<String>,
    partial: BTreeMap<String, u64>,
    paused: BTreeSet<String>,
    queue: VecDeque<String>,
    active: Option<Transfer>,
    completed: BTreeMap<String, std::time::Instant>,
    card_order: Vec<String>,
    menu: Option<model_menu::Menu>,
    previews: HashMap<String, model_menu::Trigger>,
    preview: Option<String>,
    selected: Option<String>,
    pending: Option<String>,
    activate_local: bool,
    loading: Option<String>,
    expanded: bool,
    radios: BTreeMap<String, model_picker::Radio>,
    storage_bytes: u64,
    available: u64,
    errors: BTreeMap<String, String>,
}
struct Workspace {
    wizard: setup_flow::Wizard,
    shell: Shell,
    focus: FocusHandle,
    heading_focus: FocusHandle,
    theme_focus: [FocusHandle; 3],
    settings_focus: FocusHandle,
    skip_focus: FocusHandle,
    detail_focus: FocusHandle,
    history_menu_focus: FocusHandle,
    history_delete_focus: FocusHandle,
    overlay: [FocusHandle; 10],
    profile: Profile,
    cfg: Config,
    draft: Config,
    progress: Progress,
    invalid: Option<recovery::Recovery>,
    p: Palette,
    control: session::Control,
    host: platform::Host,
    tray_state: Option<platform::TrayState>,
    tray_notice: Option<(&'static str, bool)>,
    retry_missing_model: bool,
    last_fallback: bool,
    engine: Engine,
    tray: bool,
    hidden: bool,
    page: Page,
    tab: Tab,
    phase: Phase,
    kind: Kind,
    level: Level,
    pill: Option<Entity<Pill>>,
    pill_enabled: bool,
    shortcut: Result<(), String>,
    shortcut_label: Option<String>,
    busy: Option<&'static str>,
    notice: Option<(String, bool)>,
    feedback: feedback::Feedback,
    update_request: u64,
    display_version: String,
    install_ticket: Option<Arc<()>>,
    confirm: Option<Pending>,
    expanded: Option<&'static str>,
    devices: Vec<audio::InputDevice>,
    device_scan: u64,
    dirty: bool,
    provider_checked: bool,
    fields: HashMap<&'static str, Entity<InputState>>,
    areas: HashMap<&'static str, Entity<TextareaState>>,
    key_status: [credentials::Storage; 2],
    autostart: bool,
    library: Library,
    activity: activity::Activity,
    query: String,
    limit: u32,
    copied: Option<String>,
    copy_reset: Option<Task<()>>,
    opened: Option<String>,
    latest: Option<Entry>,
    result_detail: Option<String>,
    storage_error: bool,
    month: NaiveDate,
    day: Option<NaiveDate>,
    update: Option<updates::Update>,
    pending: bool,
}
impl Workspace {
    fn new(
        profile: Profile,
        background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = profile.load();
        let invalid = config.as_ref().err().map(recovery::Recovery::new);
        let cfg = config.unwrap_or_default();
        let progress = if invalid.is_none() {
            profile.progress(&cfg).unwrap_or_default()
        } else {
            Progress::default()
        };
        let engine = Engine::new(profile.clone());
        let (control, ui, events) = session::spawn(
            profile.clone(),
            Arc::new(cfg.clone()),
            engine.clone(),
            progress.complete,
            platform::desktop,
        );
        let host = platform::start(profile.clone(), control.clone(), ui, cfg.app.clone());
        let p = Palette::from(&cfg, window.appearance());
        let mut view = Self {
            wizard: setup_flow::Wizard::resume(&progress),
            shell: Shell::default(),
            focus: cx.focus_handle(),
            theme_focus: std::array::from_fn(|_| cx.focus_handle()),
            settings_focus: cx.focus_handle(),
            heading_focus: cx.focus_handle(),
            skip_focus: cx.focus_handle().tab_stop(true),
            detail_focus: cx.focus_handle(),
            history_menu_focus: cx.focus_handle().tab_stop(true),
            history_delete_focus: cx.focus_handle().tab_stop(true),
            overlay: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            pill_enabled: pill::enabled(&profile).unwrap_or(true),
            display_version: updates::display_version(&profile),
            profile,
            progress,
            p,
            control,
            host,
            tray_state: None,
            tray_notice: None,
            retry_missing_model: false,
            last_fallback: false,
            engine,
            invalid,
            tray: false,
            hidden: background,
            page: Page::Home,
            tab: Tab::Appearance,
            cfg: cfg.clone(),
            draft: cfg,
            phase: Phase::Idle,
            kind: Kind::Dictation,
            level: Level::default(),
            pill: None,
            shortcut: Err("Checking the shortcut…".into()),
            shortcut_label: None,
            busy: None,
            notice: None,
            feedback: feedback::Feedback::default(),
            update_request: 0,
            install_ticket: None,
            confirm: None,
            expanded: None,
            devices: Vec::new(),
            device_scan: 0,
            dirty: false,
            provider_checked: false,
            fields: HashMap::new(),
            areas: HashMap::new(),
            key_status: Default::default(),
            autostart: false,
            library: Library::default(),
            activity: activity::Activity::default(),
            query: String::new(),
            limit: 50,
            copied: None,
            copy_reset: None,
            opened: None,
            latest: None,
            result_detail: None,
            storage_error: false,
            month: Local::now().date_naive().with_day(1).unwrap(),
            day: None,
            update: None,
            pending: false,
        };
        view.library.radios = models::catalog()
            .iter()
            .map(|m| (m.id.clone(), model_picker::Radio::new(cx)))
            .collect();
        view.init_previews(window, cx);
        view.make_fields(window, cx);
        let weak = cx.weak_entity();
        let id = window.window_handle().window_id();
        cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle().window_id() == id
                && matches!(
                    event.keystroke.key.as_str(),
                    "tab"
                        | "escape"
                        | "enter"
                        | "up"
                        | "down"
                        | "left"
                        | "right"
                        | "home"
                        | "end"
                        | "space"
                )
            {
                let _ = weak.update(cx, |view, cx| view.intercept(&event.keystroke, w, cx));
            }
        })
        .detach();
        view.shell.calendar_handle = Some(cx.focus_handle());
        cx.on_focus(&view.skip_focus, window, |_, _, cx| cx.notify())
            .detach();
        cx.on_blur(&view.skip_focus, window, |_, _, cx| cx.notify())
            .detach();
        window.focus(
            if view.progress.complete && view.invalid.is_none() {
                &view.heading_focus
            } else {
                &view.focus
            },
            cx,
        );
        view.apply_theme(window, cx);
        view.refresh(window, cx);
        view.sync_pill(cx);
        view.sync_tray();
        cx.observe_self(|view, _| view.sync_tray()).detach();
        view.refresh_devices(window, cx);
        view.restore_pending_model();
        view.refresh_models(window, cx);
        view.key_info();
        view.autostart = platform::autostart(&view.profile);
        cx.observe_window_activation(window, |v, w, cx| {
            if !w.is_window_active() && v.shell.shortcut.is_some() {
                v.end_edit();
                cx.notify();
            }
            if v.invalid.is_none() && !v.progress.complete {
                v.arm_practice(w);
            }
        })
        .detach();
        cx.observe_window_appearance(window, |view, w, cx| view.apply_theme(w, cx))
            .detach();
        cx.on_app_quit(|view, _| {
            if let Some(stop) = &view.wizard.checking {
                stop.store(true, Ordering::Release);
            }
            if let Some(active) = &view.library.active {
                active.stop.store(true, Ordering::Release);
            }
            view.control.send(CaptureAction::Quit);
            async {}
        })
        .detach();
        let model_changes = view.engine.local.changes();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(()) = model_changes.recv().await {
                if this.update_in(cx, |_, _, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update_in(cx, |view, w, cx| view.event(event, w, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if !view.profile.isolated && updates::supported() {
            if view.progress.complete {
                view.check_pending(release::Check::Startup, window, cx);
            }
            // Finishing or skipping setup keeps this workspace alive.
            if cfg!(windows) {
                cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_secs(6 * 3600))
                            .await;
                        if this
                            .update_in(cx, |v, w, cx| {
                                if v.progress.complete
                                    && v.invalid.is_none()
                                    && v.busy.is_none()
                                    && !v.dirty
                                    && !v.pending
                                    && (v.cfg.desktop.check_updates || v.cfg.desktop.auto_install)
                                {
                                    v.check_pending(release::Check::Periodic, w, cx);
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
            }
        }
        if view.invalid.is_some() || !view.progress.complete {
            view.show(window, cx);
        }
        view
    }
    fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.p = Palette {
            keyboard_cues: self.p.keyboard_cues,
            ..Palette::from(&self.draft, window.appearance())
        };
        Theme::change(
            if self.p.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        let theme = Theme::global_mut(cx);
        theme.font_family = "Inter".into();
        theme.foreground = self.p.ink;
        theme.muted_foreground = self.p.quiet;
        theme.caret = self.p.ink;
        theme.selection = self.p.primary.opacity(0.25);
        platform::decorate(window, self.p.dark);
        cx.notify();
    }
    fn show(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.hidden = false;
        platform::visibility(w, true);
        w.activate_window();
        cx.activate(true);
        cx.notify();
    }
    fn event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        self.host.report.observe(&event, &self.engine.local);
        if cfg!(windows) {
            self.feedback.observe_dictation(
                &event,
                self.kind,
                self.phase,
                self.cfg.app.max_recording_seconds,
            );
        }
        match event {
            Event::Phase(phase, kind) => {
                if phase != Phase::Retry {
                    self.retry_missing_model = false;
                }
                self.phase = phase;
                self.kind = kind;
                self.host.status(phase, kind);
                if phase == Phase::Starting {
                    if kind != Kind::Microphone {
                        self.tray_notice = None;
                    }
                    self.notice = None;
                }
                if phase != Phase::Listening {
                    self.level = Level::default();
                }
                self.sync_pill(cx);
                if !phase.busy() {
                    self.try_pending_model(window, cx);
                }
            }
            Event::Meter(level) => {
                self.level = level;
                self.sync_pill(cx);
                if self.hidden || self.kind == Kind::Dictation {
                    return;
                }
            }
            Event::Tray(ok) => {
                self.tray = ok;
                if !ok && self.hidden {
                    self.show(window, cx);
                }
            }
            Event::Open => self.show(window, cx),
            Event::Settings => {
                self.show(window, cx);
                if self.progress.complete && self.invalid.is_none() {
                    self.go(Page::Settings, window, cx);
                }
            }
            Event::Reload
                if self
                    .invalid
                    .as_ref()
                    .is_some_and(recovery::Recovery::complete) =>
            {
                self.show(window, cx)
            }
            Event::Reload => {
                if self.dirty || self.busy.is_some() || self.phase.busy() {
                    self.error("Finish your current changes or recording before reloading.");
                } else {
                    self.dispatch(Cmd::Reload, window, cx);
                }
            }
            Event::Quit => {
                let _ = self.flush(window, cx);
                cx.quit();
                return;
            }
            Event::RetryProblem(error) => {
                self.retry_missing_model = error == online::Failure::MissingModel;
                self.try_pending_model(window, cx);
                self.tray_notice = Some(match error {
                    online::Failure::NoMemory => ("Not enough memory for speech model", true),
                    online::Failure::MissingModel => ("Speech model not downloaded", false),
                    _ => ("Awaiting retry", true),
                });
                self.result_detail = Some(format!(
                    "{} Starting a new dictation replaces this recording.",
                    error.retry_guidance()
                ));
                if self.hidden {
                    self.show(window, cx);
                }
            }
            Event::Notice(notice) => {
                use session::Problem;
                if notice.kind == Kind::Dictation {
                    let (title, error, detail) = match notice.problem {
                        Problem::NoSpeech => (
                            "No speech detected",
                            false,
                            "Nothing inserted. Try recording again.",
                        ),
                        Problem::Microphone | Problem::Disconnect | Problem::Interrupted => (
                            "Microphone unavailable",
                            true,
                            "Open Settings to choose a microphone and test input.",
                        ),
                        Problem::Expired => (
                            "Retry expired",
                            true,
                            "Pending audio discarded. Start a new dictation.",
                        ),
                        _ => (
                            "Recording failed",
                            true,
                            "Check Settings and try recording again.",
                        ),
                    };
                    self.tray_notice = Some((title, error));
                    self.result_detail = Some(detail.into());
                    #[cfg(target_os = "linux")]
                    self.host
                        .outcome("No text was inserted. Check Caelum for details.");
                } else {
                    self.error(notice.problem.message());
                }
            }
            Event::ShortcutStatus(status) => {
                self.shortcut = status;
                self.shortcut_label = None;
            }
            Event::ShortcutLabel(label) => self.shortcut_label = Some(label),
            Event::MicrophoneOk => {
                self.checked("microphone");
                self.shell.mic_passed = true;
                if !self.shell.mic {
                    self.info("We hear you ✓");
                }
            }
            Event::PracticeResult(text) => {
                self.checked("practice");
                self.put("practice", &text, window, cx);
                self.wizard.skip = false;
            }
            Event::Done {
                entry,
                fallback,
                storage_error,
                ..
            } => {
                #[cfg(windows)]
                platform::record_latency(entry.latency_ms);
                self.tray_notice = None;
                self.last_fallback = fallback;
                self.storage_error = storage_error;
                #[cfg(target_os = "linux")]
                self.host.outcome(if entry.copied == 1 {
                    "Text wasn’t inserted. You can view the transcript on Home."
                } else if fallback && entry.engine == "online" {
                    "Done · used Cloud"
                } else if fallback {
                    "Done · used this computer"
                } else {
                    "Dictation inserted."
                });
                self.result_detail = Some(tray::outcome(&entry, fallback).1.into());
                self.latest = Some(*entry);
                self.refresh(window, cx);
            }
            Event::Forget => {
                self.tray_notice = None;
                #[cfg(target_os = "linux")]
                self.host.outcome("Recording cancelled.");
                self.shell.correction = None;
                self.put("correction", "", window, cx);
                self.put("spelling", "", window, cx);
                self.latest = None;
                self.result_detail = None;
                self.storage_error = false;
                self.opened = None;
                self.put("practice", "", window, cx);
                self.notice = None;
            }
        }
        cx.notify();
    }
    fn checked(&mut self, step: &str) {
        if self.progress.complete {
            return;
        }
        self.progress.checked(step);
        if let Err(e) = self.profile.save_progress(&self.progress, &self.cfg) {
            self.error(e.to_string());
        }
    }
    fn info(&mut self, s: impl Into<String>) {
        self.notice = Some((s.into(), false));
    }
    fn error(&mut self, s: impl Into<String>) {
        self.notice = Some((s.into(), true));
    }
    fn end_test(&mut self) {
        self.control.send(CaptureAction::TestShortcut(false));
    }
    fn refresh_devices(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.device_scan += 1;
        let scan = self.device_scan;
        background(w, cx, audio::devices, move |v, result, _, _| {
            if scan == v.device_scan {
                match result {
                    Ok(list) => v.update_devices(list),
                    Err(e) => v.error(e.to_string()),
                }
            }
        });
    }
    fn refresh(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // A newer History search can supersede this read before it finishes.
        self.activity.needs_summary = true;
        self.refresh_rows(w, cx);
    }
    fn refresh_rows(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.invalid.is_some() {
            return;
        }
        let revision = self.activity.begin();
        let needs_summary = self.activity.needs_summary;
        let p = self.profile.clone();
        let (query, limit, opts) = (
            self.query.clone(),
            self.screen_page()
                .history_limit(self.latest.as_ref(), self.limit),
            self.cfg.desktop.clone(),
        );
        background(
            w,
            cx,
            move || activity::Activity::read(&p, &opts, &query, limit, needs_summary),
            move |v, result, _, _| {
                v.activity.apply(revision, result);
            },
        );
    }
}

fn background<T: Send + 'static>(
    window: &mut Window,
    cx: &mut Context<Workspace>,
    job: impl FnOnce() -> Result<T> + Send + 'static,
    done: impl FnOnce(&mut Workspace, Result<T>, &mut Window, &mut Context<Workspace>) + 'static,
) {
    let task = cx.background_executor().spawn(async move { job() });
    cx.spawn_in(window, async move |weak, cx| {
        let result = task.await;
        let _ = weak.update_in(cx, |view, w, cx| {
            done(view, result, w, cx);
            cx.notify();
        });
    })
    .detach();
}

impl Workspace {
    fn banner(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let p = self.p;
        let (message, error) = if let Some(busy) = self.busy {
            (busy.to_owned(), false)
        } else {
            self.notice.clone()?
        };
        let color = if error { p.danger } else { p.accent };
        Some(
            hstack()
                .id("notice")
                .role(Role::Status)
                .aria_label(message.clone())
                .w_full()
                .flex_shrink_0()
                .rounded(px(8.))
                .px(px(12.))
                .py(px(5.))
                .gap(px(10.))
                .bg(color.opacity(0.08))
                .child(text(message, 13., if error { p.danger } else { p.ink }).flex_1())
                .when(self.busy.is_none(), |d| {
                    d.child(icon_button(
                        p,
                        cx,
                        "dismiss",
                        "Dismiss",
                        Icon::X,
                        Cmd::Dismiss,
                    ))
                }),
        )
    }
}

const INTER: &[u8] = include_bytes!("../../assets/Inter.ttf");

// gpui-component probes a deliberately missing family during init. Inter is
// our UI face, but only Noto Sans is in GPUI's built-in fallback list. A
// minimal Linux image can have no installed member of that list.
#[cfg(target_os = "linux")]
fn register_linux_fonts(cx: &App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(INTER),
        Cow::Borrowed(include_bytes!("../../assets/NotoSans-Regular.ttf")),
    ])
}

pub fn run(profile: Profile, background: bool) {
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            #[cfg(target_os = "linux")]
            if let Err(error) = register_linux_fonts(cx) {
                eprintln!("Could not load desktop fonts: {error}");
                cx.quit();
                return;
            }
            gpui_component::init(cx);
            #[cfg(not(target_os = "linux"))]
            let _ = cx.text_system().add_fonts(vec![Cow::Borrowed(INTER)]);
            let onboarding = profile
                .load()
                .and_then(|cfg| profile.progress(&cfg))
                .is_ok_and(|p| !p.complete);
            let initial = if onboarding {
                size(px(660.), px(500.))
            } else {
                size(px(960.), px(720.))
            };
            let bounds = cx.primary_display().map_or_else(
                || Bounds::centered(None, initial, cx),
                |display| {
                    let area = display.visible_bounds();
                    let width = initial.width.min(area.size.width);
                    let height = initial.height.min(area.size.height);
                    Bounds::centered_at(area.center(), size(width, height))
                },
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(480.), px(480.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Caelum".into()),
                    ..Default::default()
                }),
                app_id: Some("io.caelum.Dictation".into()),
                show: !background,
                focus: !background,
                ..Default::default()
            };
            let open = cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| Workspace::new(profile, background, window, cx));
                let weak = view.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    weak.update(cx, |view, cx| {
                        let _ = view.flush(window, cx);
                        if !view.progress.complete {
                            view.control.send(CaptureAction::ArmPractice(None));
                        }
                        if view.tray && platform::visibility(window, false) {
                            view.hidden = true;
                            false
                        } else {
                            view.control.send(CaptureAction::Quit);
                            cx.quit();
                            true
                        }
                    })
                    .unwrap_or(true)
                });
                #[cfg(target_os = "linux")]
                if background {
                    platform::visibility(window, false);
                }
                if !background {
                    platform::visibility(window, true);
                    cx.activate(true);
                }
                cx.new(|cx| Root::new(view, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = open.await {
                    eprintln!("Could not open Caelum: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}

#[cfg(test)]
mod page_tests {
    use super::Page;

    #[test]
    fn editor_uses_vocabulary() {
        assert_eq!(Page::Dictionary.label(), "Vocabulary");
    }

    #[test]
    fn only_history_can_copy_saved_transcripts() {
        assert!(Page::History.can_copy_transcript());
        for page in [
            Page::Home,
            Page::Insights,
            Page::Dictionary,
            Page::Models,
            Page::Settings,
        ] {
            assert!(!page.can_copy_transcript());
        }
    }
}
