//! MPRIS, scoped to a single capture. A well-known player name may change
//! owners. Always address the unique connection from the original session.
use super::{bus::*, *};
use crate::session::Media;
use std::collections::{BTreeSet, HashMap};
use zbus::{
    Connection,
    zvariant::{OwnedObjectPath, OwnedValue},
};

const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";

type Props = HashMap<String, OwnedValue>;
struct Player {
    owner: String,
    track: Option<OwnedObjectPath>,
}
struct Paused {
    bus: Connection,
    players: Vec<Player>,
}
impl Media for Paused {}

async fn properties(bus: &Connection, owner: &str) -> Result<Props> {
    timeout(
        300,
        call(bus, owner, PATH, PROPERTIES, "GetAll", &(PLAYER,)),
    )
    .await
}
fn track(mut props: Props) -> Option<OwnedObjectPath> {
    let mut data = Props::try_from(props.remove("Metadata")?).ok()?;
    data.remove("mpris:trackid")?.try_into().ok()
}
fn flag(props: &Props, name: &str) -> Option<bool> {
    props.get(name)?.try_into().ok()
}
fn status(props: &Props) -> Option<&str> {
    props.get("PlaybackStatus")?.try_into().ok()
}

async fn pause_player(bus: Connection, owner: String) -> Option<Player> {
    let props = properties(&bus, &owner).await.ok()?;
    if status(&props) != Some("Playing")
        || flag(&props, "CanPause") != Some(true)
        || flag(&props, "CanControl") == Some(false)
    {
        return None;
    }
    let track = track(props);
    // A timeout may follow a successful Pause. Retain the owner in that case.
    let _ = timeout(300, call::<()>(&bus, &owner, PATH, PLAYER, "Pause", &())).await;
    Some(Player { owner, track })
}

async fn playing(bus: &Connection) -> Result<BTreeSet<String>> {
    let names: Vec<String> = daemon(bus, "ListNames", &()).await?;
    let tasks = names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .take(32)
        .map(|name| {
            let bus = bus.clone();
            smol::spawn(async move { daemon::<String>(&bus, "GetNameOwner", &(name,)).await })
        })
        .collect::<Vec<_>>();
    let mut owners = BTreeSet::new();
    for task in tasks {
        if let Ok(name) = task.await
            && name.starts_with(':')
        {
            owners.insert(name);
        }
    }
    Ok(owners)
}
pub(super) fn pause() -> Option<Box<dyn Media>> {
    smol::block_on(async {
        let bus = timeout(300, async { Ok(Connection::session().await?) })
            .await
            .ok()?;
        let owners = timeout(300, playing(&bus)).await.ok()?;
        let tasks = owners
            .into_iter()
            .map(|name| smol::spawn(pause_player(bus.clone(), name)))
            .collect::<Vec<_>>();
        let mut players = Vec::new();
        for task in tasks {
            if let Some(player) = task.await {
                players.push(player);
            }
        }
        if players.is_empty() {
            return None;
        }
        Some(Box::new(Paused { bus, players }) as Box<dyn Media>)
    })
}

impl Drop for Paused {
    fn drop(&mut self) {
        let tasks = self
            .players
            .drain(..)
            .map(|player| {
                let bus = self.bus.clone();
                smol::spawn(async move {
                    let owner = &player.owner;
                    if let Ok(props) = properties(&bus, owner).await
                        && status(&props) == Some("Paused")
                        && flag(&props, "CanPlay") == Some(true)
                        && track(props) == player.track
                    {
                        let _ =
                            timeout(300, call::<()>(&bus, owner, PATH, PLAYER, "Play", &())).await;
                    }
                })
            })
            .collect::<Vec<_>>();
        smol::block_on(async {
            for task in tasks {
                task.await;
            }
        });
    }
}
