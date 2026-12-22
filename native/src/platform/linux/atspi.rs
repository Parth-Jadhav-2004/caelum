//! Track a specific accessible object, never its text contents. A compositor
//! window alone cannot distinguish two editor panes or an editor and a password box.
use super::{bus::*, *};
use std::collections::HashMap;
use zbus::{
    Connection,
    connection::Builder,
    zvariant::{OwnedObjectPath, OwnedValue},
};

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";
const EDITABLE: &str = "org.a11y.atspi.EditableText";
const ACTIVE: u32 = 1;
const EDITABLE_STATE: u32 = 7;
const FOCUSED: u32 = 12;
const READ_ONLY: u32 = 43;
const PASSWORD: u32 = 40;
const TERMINAL: u32 = 60;
const ENTRY: u32 = 79;
const SECTION: u32 = 85;
const WINDOWS: [u32; 3] = [16, 23, 69];

type Object = (String, OwnedObjectPath);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Field {
    bus_id: String,
    owner: String,
    path: String,
    window: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Probe {
    #[default]
    Unknown,
    Blocked,
    Edit(Field),
    Keys(Field, bool),
}
fn combine(probes: impl Iterator<Item = Probe>) -> Probe {
    let mut candidates = probes.filter(|p| p != &Probe::Unknown);
    let one = candidates.next().unwrap_or_default();
    if candidates.next().is_some() {
        Probe::Blocked
    } else {
        one
    }
}
fn state(flags: &[u32], index: u32) -> bool {
    flags
        .get((index / 32) as usize)
        .is_some_and(|bits| bits & (1 << (index % 32)) != 0)
}
fn eligible(flags: &[u32]) -> bool {
    state(flags, FOCUSED) && state(flags, EDITABLE_STATE) && !state(flags, READ_ONLY)
}
fn classify(
    field: Field,
    role: u32,
    flags: &[u32],
    interfaces: &[String],
    password: bool,
    terminal: bool,
) -> Probe {
    if password || role == PASSWORD || state(flags, READ_ONLY) || !state(flags, FOCUSED) {
        return Probe::Blocked;
    }
    let text = interfaces.iter().any(|s| s == TEXT);
    if role == TERMINAL && text {
        return Probe::Keys(field, true);
    }
    if terminal || !eligible(flags) {
        return Probe::Blocked;
    }
    if interfaces.iter().any(|s| s == EDITABLE) {
        Probe::Edit(field)
    } else if role == ENTRY && text {
        Probe::Keys(field, false)
    } else {
        Probe::Blocked
    }
}
async fn connect() -> Result<(Connection, String)> {
    let session = Connection::session().await?;
    let address: String = call(
        &session,
        "org.a11y.Bus",
        "/org/a11y/bus",
        "org.a11y.Bus",
        "GetAddress",
        &(),
    )
    .await?;
    let bus = Builder::address(address.as_str())?.build().await?;
    let id = daemon(&bus, "GetId", &()).await?;
    Ok((bus, id))
}
async fn flags(bus: &Connection, owner: &str, path: &str) -> Result<Vec<u32>> {
    call(bus, owner, path, ACCESSIBLE, "GetState", &()).await
}
async fn property(
    bus: &Connection,
    owner: &str,
    path: &str,
    iface: &str,
    key: &str,
) -> Result<OwnedValue> {
    call(bus, owner, path, PROPERTIES, "Get", &(iface, key)).await
}
async fn collection(
    bus: &Connection,
    bus_id: &str,
    owner: &str,
    root: &str,
    focused_pid: bool,
) -> Result<Probe> {
    // Chromium can also report a noneditable toolbar section as focused.
    // Request a third result so a second field cannot be silently truncated.
    let rule = (
        vec![1i32 << FOCUSED, 0],
        1i32,
        HashMap::<String, String>::new(),
        1i32,
        Vec::<i32>::new(),
        1i32,
        Vec::<String>::new(),
        1i32,
        false,
    );
    let matches: Vec<Object> = call(
        bus,
        owner,
        root,
        "org.a11y.atspi.Collection",
        "GetMatches",
        &(rule, 1u32, 3i32, true),
    )
    .await?;
    if matches.len() > 2 || matches.iter().any(|(name, _)| name != owner) {
        return Ok(Probe::Blocked);
    }
    let mut matches = matches;
    if matches.len() == 2 {
        if !focused_pid {
            return Ok(Probe::Blocked);
        }
        for index in 0..2 {
            let path = &matches[index].1;
            let role: u32 = call(bus, owner, path, ACCESSIBLE, "GetRole", &()).await?;
            if role == SECTION && !state(&flags(bus, owner, path).await?, EDITABLE_STATE) {
                matches.remove(index);
                break;
            }
        }
        if matches.len() != 1 {
            return Ok(Probe::Blocked);
        }
    }
    let Some((_, path)) = matches.pop() else {
        return Ok(Probe::Unknown);
    };
    let mut cursor = path.clone();
    let mut terminal = false;
    let mut password = false;
    let mut role = 0;
    for depth in 0..64 {
        let kind: u32 = call(bus, owner, &cursor, ACCESSIBLE, "GetRole", &()).await?;
        if depth == 0 {
            role = kind;
        }
        terminal |= kind == TERMINAL;
        password |= kind == PASSWORD;
        if WINDOWS.contains(&kind) {
            // Chromium sometimes omits ACTIVE even for the compositor's active PID.
            let active = state(&flags(bus, owner, &cursor).await?, ACTIVE);
            if !focused_pid && !active {
                return Ok(Probe::Unknown);
            }
            if password {
                return Ok(Probe::Blocked);
            }
            let field = Field {
                bus_id: bus_id.into(),
                owner: owner.into(),
                path: path.to_string(),
                window: cursor.to_string(),
            };
            let current = flags(bus, owner, &path).await?;
            let interfaces: Vec<String> =
                call(bus, owner, &path, ACCESSIBLE, "GetInterfaces", &()).await?;
            let probe = classify(field, role, &current, &interfaces, false, terminal);
            if matches!(probe, Probe::Keys(..)) && !active {
                return Ok(Probe::Blocked);
            }
            return Ok(probe);
        }
        let parent: Object = property(bus, owner, &cursor, ACCESSIBLE, "Parent")
            .await?
            .try_into()?;
        if parent.0 != owner {
            break;
        }
        cursor = parent.1;
    }
    Ok(if password {
        Probe::Blocked
    } else {
        Probe::Unknown
    })
}

// Some applications only implement Cache. Discard names and descriptions
// as soon as the reply is decoded, and retain just the coordinates of focus.
type Row = (
    Object,
    Object,
    Object,
    i32,
    i32,
    Vec<String>,
    String,
    u32,
    String,
    Vec<u32>,
);
async fn cache(bus: &Connection, bus_id: &str, owner: &str) -> Result<Probe> {
    let rows: Vec<Row> = call(
        bus,
        owner,
        "/org/a11y/atspi/cache",
        "org.a11y.atspi.Cache",
        "GetItems",
        &(),
    )
    .await?;
    let nodes = rows
        .into_iter()
        .filter(|row| row.0.0 == owner)
        .map(|row| (row.0.1, (row.2, row.5, row.7, row.9)))
        .collect::<HashMap<_, _>>();
    let mut results = Vec::new();
    for (path, first) in nodes.iter().filter(|(_, item)| state(&item.3, FOCUSED)) {
        let mut cursor = path;
        let mut password = false;
        let mut terminal = false;
        for _ in 0..64 {
            let Some((parent, _, role, states)) = nodes.get(cursor) else {
                break;
            };
            password |= *role == PASSWORD;
            terminal |= *role == TERMINAL;
            if WINDOWS.contains(role) {
                if state(states, ACTIVE) {
                    let field = Field {
                        bus_id: bus_id.into(),
                        owner: owner.into(),
                        path: path.to_string(),
                        window: cursor.to_string(),
                    };
                    results.push(classify(
                        field, first.2, &first.3, &first.1, password, terminal,
                    ));
                }
                break;
            }
            if parent.0 != owner {
                break;
            }
            cursor = &parent.1;
        }
    }
    Ok(combine(results.into_iter()))
}

async fn application(
    bus: Connection,
    id: String,
    owner: String,
    root: OwnedObjectPath,
    pid: Option<u32>,
) -> Result<Probe> {
    let process: u32 = daemon(&bus, "GetConnectionUnixProcessID", &(owner.as_str(),)).await?;
    if process == std::process::id() || pid.is_some_and(|p| p != process) {
        return Ok(Probe::Unknown);
    }
    match collection(&bus, &id, &owner, &root, pid.is_some()).await {
        Err(_) => cache(&bus, &id, &owner).await,
        Ok(probe) => Ok(probe),
    }
}

// A successful XSendEvent only confirms that X11 accepted the request.
// Read only numeric caret and selection state, never the user's text.
pub(super) enum Caret {
    Terminal(i32),
    Entry { start: i32, end: i32, count: i32 },
}

impl Caret {
    pub(super) fn confirms_edit(&self, after: &Self, added: i32) -> bool {
        match (self, after) {
            // Terminal offsets follow the screen grid and can wrap or scroll.
            (Self::Terminal(a), Self::Terminal(b)) => a != b,
            (
                Self::Entry { start, end, count },
                Self::Entry {
                    start: a,
                    end: b,
                    count: total,
                },
            ) => {
                // A maxlength limit can collapse the selection after just a prefix.
                a == b
                    && start.checked_add(added) == Some(*a)
                    && (count - (end - start)).checked_add(added) == Some(*total)
            }
            _ => false,
        }
    }
}

pub(super) fn caret(field: &Field, terminal: bool) -> Option<Caret> {
    smol::block_on(timeout(350, async {
        let (bus, id) = connect().await?;
        ensure!(id == field.bus_id, "Accessibility bus changed.");
        let offset: i32 = property(&bus, &field.owner, &field.path, TEXT, "CaretOffset")
            .await?
            .try_into()?;
        ensure!(offset >= 0, "No caret.");
        // A terminal's selection is independent of its input cursor.
        if terminal {
            return Ok(Caret::Terminal(offset));
        }
        let (owner, path) = (&field.owner, &field.path);
        let count: i32 = property(&bus, owner, path, TEXT, "CharacterCount")
            .await?
            .try_into()?;
        let selections: i32 = call(&bus, owner, path, TEXT, "GetNSelections", &()).await?;
        ensure!(matches!(selections, 0 | 1), "Ambiguous selection.");
        let (start, end) = if selections == 1 {
            let (a, b): (i32, i32) =
                call(&bus, owner, path, TEXT, "GetSelection", &(0i32,)).await?;
            ensure!(
                a != b && (offset == a || offset == b),
                "Inconsistent selection."
            );
            (a.min(b), a.max(b))
        } else {
            (offset, offset)
        };
        ensure!(start >= 0 && end <= count, "Invalid text range.");
        Ok(Caret::Entry { start, end, count })
    }))
    .ok()
}

pub(super) fn focused(pid: Option<u32>) -> Probe {
    smol::block_on(timeout(650, async {
        let (bus, id) = connect().await?;
        let apps: Vec<Object> = call(
            &bus,
            "org.a11y.atspi.Registry",
            ROOT,
            ACCESSIBLE,
            "GetChildren",
            &(),
        )
        .await?;
        if apps.len() > 512 {
            return Ok(Probe::Blocked);
        }
        let tasks = apps
            .into_iter()
            .filter(|(owner, _)| owner.starts_with(':'))
            .map(|(owner, root)| {
                smol::spawn(application(bus.clone(), id.clone(), owner, root, pid))
            })
            .collect::<Vec<_>>();
        let mut replies = Vec::new();
        for task in tasks {
            if let Ok(probe) = task.await {
                replies.push(probe);
            }
        }
        Ok(combine(replies.into_iter()))
    }))
    .unwrap_or_default()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Inserted,
    FocusLost,
    Declined,
    Uncertain,
}
fn insertion_focus(window: &[u32], field: &[u32], verify_pid: impl FnOnce() -> bool) -> bool {
    (state(window, ACTIVE) || verify_pid()) && eligible(field)
}

pub(super) fn insert(field: &Field, text: &str, verify_pid: impl FnOnce() -> bool) -> Outcome {
    if text.is_empty() || text.contains('\0') || text.len() > i32::MAX as usize {
        return Outcome::Declined;
    }
    let mut result = Outcome::Declined;
    let _ = smol::block_on(timeout(1000, async {
        let (bus, id) = connect().await?;
        if id != field.bus_id {
            return Ok(());
        }
        let (owner, path) = (&field.owner, &field.path);
        let role: u32 = call(&bus, owner, path, ACCESSIBLE, "GetRole", &()).await?;
        if matches!(role, PASSWORD | TERMINAL) {
            return Ok(());
        }
        // AT-SPI has no atomic replace-selection. Never delete the selection.
        let selections: i32 = call(&bus, owner, path, TEXT, "GetNSelections", &()).await?;
        if selections != 0 {
            return Ok(());
        }
        let caret: i32 = property(&bus, owner, path, TEXT, "CaretOffset")
            .await?
            .try_into()?;
        if caret < 0 {
            return Ok(());
        }
        let window = flags(&bus, owner, &field.window).await?;
        let focused = flags(&bus, owner, path).await?;
        // Chromium can omit ACTIVE. Only a fresh compositor check can replace it.
        if !insertion_focus(&window, &focused, verify_pid) {
            result = Outcome::FocusLost;
            return Ok(());
        }
        // A timeout after dispatch must never cause a second insertion.
        result = Outcome::Uncertain;
        let inserted: bool = call(
            &bus,
            owner,
            path,
            EDITABLE,
            "InsertText",
            &(caret, text, text.len() as i32),
        )
        .await?;
        if !inserted {
            result = Outcome::Declined;
            return Ok(());
        }
        result = Outcome::Inserted;
        let after: i32 = property(&bus, owner, path, TEXT, "CaretOffset")
            .await?
            .try_into()?;
        if after == caret
            && eligible(&flags(&bus, owner, path).await?)
            && let Some(end) = caret.checked_add(text.chars().count() as i32)
        {
            let _: bool = call(&bus, owner, path, TEXT, "SetCaretOffset", &(end,)).await?;
        }
        Ok(())
    }));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn field() -> Field {
        Field {
            bus_id: "a".into(),
            owner: ":1.2".into(),
            path: "/edit".into(),
            window: "/frame".into(),
        }
    }
    #[test]
    fn compositor_evidence_only_replaces_the_window_active_flag() {
        let edit = [1 << FOCUSED | 1 << EDITABLE_STATE, 0];
        assert!(insertion_focus(&[0], &edit, || true));
        assert!(!insertion_focus(&[0], &edit, || false));
        assert!(insertion_focus(&[1 << ACTIVE], &edit, || false));
        assert!(!insertion_focus(&[0], &[1 << EDITABLE_STATE], || true));
        assert!(!insertion_focus(&[0], &[1 << FOCUSED], || true));
    }
    #[test]
    fn entry_requires_the_full_batch_after_replacing_any_selection() {
        let entry = |start, end, count| Caret::Entry { start, end, count };
        let empty = entry(0, 0, 0);
        let five = entry(5, 5, 5);
        assert!(!empty.confirms_edit(&five, 11));
        assert!(empty.confirms_edit(&entry(11, 11, 11), 11));
        let selected = entry(0, 5, 5);
        assert!(selected.confirms_edit(&five, 5));
        assert!(!selected.confirms_edit(&selected, 5));
        assert!(!selected.confirms_edit(&five, 11));
        let middle = entry(2, 6, 9);
        assert!(middle.confirms_edit(&entry(5, 5, 8), 3));
        assert!(!middle.confirms_edit(&entry(5, 5, 9), 3));
        assert!(!middle.confirms_edit(&entry(4, 4, 8), 3));
        assert!(!five.confirms_edit(&five, i32::MAX));
    }

    #[test]
    fn only_focused_terminal_or_editable_entry_gets_direct_keys() {
        let text = [TEXT.to_owned()];
        let focus = [1 << FOCUSED, 0];
        let edit = [1 << FOCUSED | 1 << EDITABLE_STATE, 0];
        assert_eq!(
            classify(field(), TERMINAL, &focus, &text, false, true),
            Probe::Keys(field(), true)
        );
        assert_eq!(
            classify(field(), ENTRY, &edit, &text, false, false),
            Probe::Keys(field(), false)
        );
        assert_eq!(
            classify(field(), ENTRY, &focus, &text, false, false),
            Probe::Blocked
        );
        assert_eq!(
            classify(field(), TERMINAL, &focus, &text, true, true),
            Probe::Blocked
        );
        assert_eq!(
            classify(field(), PASSWORD, &edit, &text, false, false),
            Probe::Blocked
        );
    }
    #[test]
    fn only_current_editable_fields_can_receive_text() {
        let flags = [1 << FOCUSED | 1 << EDITABLE_STATE, 0];
        let interfaces = [EDITABLE.to_owned()];
        assert_eq!(
            classify(field(), 61, &flags, &interfaces, false, false),
            Probe::Edit(field())
        );
        assert_eq!(
            classify(field(), PASSWORD, &flags, &interfaces, false, false),
            Probe::Blocked
        );
        assert_eq!(
            classify(field(), 61, &flags, &interfaces, true, false),
            Probe::Blocked
        );
        assert_eq!(
            classify(
                field(),
                61,
                &[flags[0], 1 << (READ_ONLY - 32)],
                &interfaces,
                false,
                false
            ),
            Probe::Blocked
        );
        assert_eq!(
            classify(field(), 61, &flags, &interfaces, false, true),
            Probe::Blocked
        );
        assert_eq!(
            classify(
                field(),
                39,
                &[1 << FOCUSED | 1 << EDITABLE_STATE],
                &[],
                false,
                false
            ),
            Probe::Blocked
        );
        assert_eq!(
            combine([Probe::Unknown, Probe::Edit(field()), Probe::Blocked].into_iter()),
            Probe::Blocked
        );
    }
}
