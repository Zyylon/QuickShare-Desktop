use anyhow::{Context, Result};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use tokio::sync::mpsc;
use tracing::{info, warn};
use zbus::zvariant::{ObjectPath, OwnedFd as ZOwnedFd, OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, interface};

/// Official Google Nearby Connections / Quick Share Bluetooth Classic RFCOMM UUID.
pub const NEARBY_RFCOMM_UUID: &str = "a82efa21-ae5c-3dde-9bbc-f16da7b16c5a";
const PROFILE_PATH: &str = "/org/quickshare/bt/profile";

/// Event emitted when a remote Quick Share peer connects over Bluetooth Classic RFCOMM
/// or is discovered via BlueZ Bluetooth scanning.
#[derive(Debug)]
#[allow(dead_code)]
pub enum BtEvent {
    IncomingRfcomm {
        device_path: String,
        fd: OwnedFd,
    },
    DiscoveredPeer {
        address: String,
        name: String,
    },
}

struct QuickShareRfcommProfile {
    tx: mpsc::UnboundedSender<BtEvent>,
}

#[interface(name = "org.bluez.Profile1")]
impl QuickShareRfcommProfile {
    fn release(&self) {
        info!("BlueZ released Quick Share RFCOMM Profile1");
    }

    fn new_connection(
        &self,
        device: ObjectPath<'_>,
        fd: ZOwnedFd,
        _fd_properties: HashMap<String, OwnedValue>,
    ) {
        info!(%device, "Incoming Quick Share Bluetooth RFCOMM connection");
        let std_fd: OwnedFd = fd.into();
        let _ = self.tx.send(BtEvent::IncomingRfcomm {
            device_path: device.to_string(),
            fd: std_fd,
        });
    }

    fn request_disconnection(&self, device: ObjectPath<'_>) {
        info!(%device, "BlueZ requested RFCOMM disconnection");
    }
}

/// Registers the Nearby Connections RFCOMM `Profile1` with BlueZ `ProfileManager1`
/// and powers on the Bluetooth adapter if needed.
pub async fn start_rfcomm_profile(tx: mpsc::UnboundedSender<BtEvent>) -> Result<Connection> {
    let conn = Connection::system()
        .await
        .context("failed to connect to system D-Bus for BlueZ RFCOMM")?;

    // Best-effort power on & discoverable
    if let Ok(adapter) = zbus::Proxy::new(
        &conn,
        "org.bluez",
        "/org/bluez/hci0",
        "org.bluez.Adapter1",
    )
    .await
    {
        let _ = adapter.set_property("Powered", true).await;
        let _ = adapter.set_property("Discoverable", true).await;
    }

    let profile_path = ObjectPath::try_from(PROFILE_PATH)?;
    let _ = conn
        .object_server()
        .remove::<QuickShareRfcommProfile, _>(&profile_path)
        .await;
    conn.object_server()
        .at(&profile_path, QuickShareRfcommProfile { tx })
        .await?;

    let mgr = zbus::Proxy::new(
        &conn,
        "org.bluez",
        "/org/bluez",
        "org.bluez.ProfileManager1",
    )
    .await?;

    let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
    opts.insert("Name", Value::from("NearbySharing"));
    opts.insert("Role", Value::from("server"));
    opts.insert("RequireAuthentication", Value::from(false));
    opts.insert("RequireAuthorization", Value::from(false));
    opts.insert("AutoConnect", Value::from(true));

    mgr.call_method("RegisterProfile", &(profile_path, NEARBY_RFCOMM_UUID, opts))
        .await
        .context("BlueZ ProfileManager1.RegisterProfile failed")?;

    info!(uuid = NEARBY_RFCOMM_UUID, "Registered Quick Share Bluetooth RFCOMM Profile1");
    Ok(conn)
}

/// Scans nearby Bluetooth devices via BlueZ (non-fatal if adapter is off or busy).
pub async fn scan_bluetooth_peers(conn: &Connection) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let adapter = match zbus::Proxy::new(conn, "org.bluez", "/org/bluez/hci0", "org.bluez.Adapter1").await {
        Ok(p) => p,
        Err(_) => return found,
    };

    let _ = adapter.call_method("StartDiscovery", &()).await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let _ = adapter.call_method("StopDiscovery", &()).await;

    let om = match zbus::Proxy::new(conn, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager").await {
        Ok(p) => p,
        Err(_) => return found,
    };

    let Ok(objects) = om
        .call::<_, _, HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>>(
            "GetManagedObjects",
            &(),
        )
        .await
    else {
        warn!("Failed to query BlueZ managed objects");
        return found;
    };

    for (_path, ifaces) in objects {
        if let Some(dev) = ifaces.get("org.bluez.Device1") {
            let is_quickshare = dev
                .get("ServiceData")
                .and_then(|v| <&zbus::zvariant::Dict<'_, '_>>::try_from(v).ok())
                .is_some_and(|dict| {
                    dict.iter().any(|(k, _)| {
                        let key_str = format!("{k:?}").to_lowercase();
                        key_str.contains("fef3") || key_str.contains("fe2c")
                    })
                })
                || dev
                    .get("UUIDs")
                    .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
                    .is_some_and(|uuids| {
                        uuids.iter().any(|u| {
                            let ul = u.to_lowercase();
                            ul.contains("fef3") || ul.contains("fe2c") || ul.contains("a82efa21")
                        })
                    });

            if !is_quickshare {
                continue;
            }

            let addr = dev
                .get("Address")
                .and_then(|v| <&str>::try_from(v).ok())
                .unwrap_or_default()
                .to_string();
            let raw_name = dev
                .get("Name")
                .and_then(|v| <&str>::try_from(v).ok())
                .or_else(|| dev.get("Alias").and_then(|v| <&str>::try_from(v).ok()))
                .unwrap_or("")
                .trim()
                .to_string();
            let looks_like_mac = raw_name.is_empty()
                || raw_name.eq_ignore_ascii_case(&addr)
                || raw_name.eq_ignore_ascii_case(&addr.replace(':', "-"))
                || (raw_name.len() == 17
                    && raw_name
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '-'));
            let name = if looks_like_mac {
                "Nearby Android Device".to_string()
            } else {
                raw_name
            };
            if !addr.is_empty() {
                found.push((addr, name));
            }
        }
    }
    found
}

/// Connects an outgoing Bluetooth RFCOMM stream to a Nearby Sharing peer via BlueZ `ConnectProfile`.
pub async fn connect_rfcomm_peer(addr: &str) -> Result<tokio::net::UnixStream> {
    let conn = Connection::system()
        .await
        .context("failed to connect to system D-Bus for BlueZ RFCOMM")?;

    let (tx, mut rx) = mpsc::unbounded_channel::<BtEvent>();
    let client_path = ObjectPath::try_from("/org/quickshare/RfcommClient")?;
    let _ = conn
        .object_server()
        .remove::<QuickShareRfcommProfile, _>(&client_path)
        .await;
    conn.object_server()
        .at(&client_path, QuickShareRfcommProfile { tx })
        .await?;

    let mgr = zbus::Proxy::new(
        &conn,
        "org.bluez",
        "/org/bluez",
        "org.bluez.ProfileManager1",
    )
    .await?;

    let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
    opts.insert("Name", Value::from("NearbySharingClient"));
    opts.insert("Role", Value::from("client"));
    opts.insert("RequireAuthentication", Value::from(false));
    opts.insert("RequireAuthorization", Value::from(false));
    let _ = mgr
        .call_method("RegisterProfile", &(client_path.clone(), NEARBY_RFCOMM_UUID, opts))
        .await;

    let dev_path = format!("/org/bluez/hci0/dev_{}", addr.replace(':', "_").to_uppercase());
    let dev = zbus::Proxy::new(&conn, "org.bluez", dev_path.as_str(), "org.bluez.Device1").await?;
    dev.call_method("ConnectProfile", &(NEARBY_RFCOMM_UUID,))
        .await
        .with_context(|| format!("Bluetooth RFCOMM ConnectProfile failed for {addr}"))?;

    let ev = tokio::time::timeout(std::time::Duration::from_secs(6), rx.recv())
        .await
        .context("timed out waiting for BlueZ RFCOMM connection")?
        .context("BlueZ RFCOMM channel closed")?;

    let _ = mgr.call_method("UnregisterProfile", &(client_path,)).await;

    let BtEvent::IncomingRfcomm { fd, .. } = ev else {
        anyhow::bail!("unexpected Bluetooth event waiting for RFCOMM connection");
    };
    let std_stream = std::os::unix::net::UnixStream::from(fd);
    std_stream.set_nonblocking(true)?;
    tokio::net::UnixStream::from_std(std_stream).context("failed to wrap RFCOMM fd as UnixStream")
}
