//! Short-lived connections for desktop services. Never log method bodies.
use super::*;
use serde::{Serialize, de::DeserializeOwned};
use zbus::{Connection, zvariant::Type};

pub(super) async fn call<T: DeserializeOwned + Type>(
    bus: &Connection,
    owner: &str,
    path: &str,
    iface: &str,
    method: &str,
    args: &(impl Serialize + Type),
) -> Result<T> {
    let msg = bus
        .call_method(Some(owner), path, Some(iface), method, args)
        .await?;
    Ok(msg.body().deserialize()?)
}

pub(super) async fn daemon<T: DeserializeOwned + Type>(
    bus: &Connection,
    method: &str,
    args: &(impl Serialize + Type),
) -> Result<T> {
    call(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        method,
        args,
    )
    .await
}

pub(super) const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
