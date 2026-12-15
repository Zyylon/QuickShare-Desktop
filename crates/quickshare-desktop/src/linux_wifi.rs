use anyhow::{Context, Result, bail};
use quickshare_core::transport::{DirectWifiLink, TransportMedium};
use rand::Rng;
use tokio::process::Command;
use tracing::{info, warn};

/// Manages temporary Wi-Fi Direct / SoftAP links on Ubuntu via NetworkManager (`nmcli`).
#[allow(dead_code)]
pub struct LinuxDirectWifi {
    active_connection: Option<String>,
}

#[allow(dead_code)]
impl LinuxDirectWifi {
    pub fn new() -> Self {
        Self {
            active_connection: None,
        }
    }

    /// Finds the primary Wi-Fi interface name (e.g., `wlp3s0`).
    pub async fn detect_wifi_interface() -> Result<String> {
        let out = Command::new("nmcli")
            .args(["-t", "-f", "DEVICE,TYPE", "device"])
            .output()
            .await
            .context("failed to run nmcli")?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some((dev, ty)) = line.split_once(':')
                && ty.trim() == "wifi"
            {
                return Ok(dev.trim().to_string());
            }
        }
        bail!("no Wi-Fi interface found via NetworkManager")
    }

    /// Starts a temporary SoftAP hotspot for direct high-speed Quick Share transfer.
    pub async fn start_hotspot(&mut self, endpoint_id: &str, port: u16) -> Result<DirectWifiLink> {
        let ifname = Self::detect_wifi_interface().await?;
        let ssid = format!("DIRECT-QS-{endpoint_id}");
        let password = generate_wpa2_passphrase();
        let con_name = format!("QuickShare-Hotspot-{endpoint_id}");

        let output = Command::new("nmcli")
            .args([
                "device",
                "wifi",
                "hotspot",
                "ifname",
                &ifname,
                "con-name",
                &con_name,
                "ssid",
                &ssid,
                "password",
                &password,
            ])
            .output()
            .await
            .context("failed to start NetworkManager hotspot")?;

        if !output.status.success() {
            bail!(
                "nmcli hotspot failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        self.active_connection = Some(con_name);
        info!(%ifname, %ssid, port, "Started temporary Quick Share Wi-Fi hotspot");

        Ok(DirectWifiLink {
            medium: TransportMedium::WifiHotspot,
            ssid,
            password,
            gateway: "10.42.0.1".to_string(), // NetworkManager shared-mode default gateway
            port,
            frequency_mhz: 2437,
        })
    }

    /// Connects the local Wi-Fi adapter to a peer's temporary Wi-Fi Direct / SoftAP network.
    pub async fn connect_to_peer(&mut self, ssid: &str, password: &str) -> Result<()> {
        let ifname = Self::detect_wifi_interface().await?;
        let output = Command::new("nmcli")
            .args([
                "device",
                "wifi",
                "connect",
                ssid,
                "password",
                password,
                "ifname",
                &ifname,
            ])
            .output()
            .await
            .context("failed to connect to peer Wi-Fi Direct/Hotspot")?;

        if !output.status.success() {
            bail!(
                "nmcli connect failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        self.active_connection = Some(ssid.to_string());
        info!(%ssid, %ifname, "Connected to peer Quick Share direct Wi-Fi");
        Ok(())
    }

    /// Tears down any temporary hotspot/peer connection created for a transfer.
    pub async fn teardown(&mut self) {
        if let Some(con) = self.active_connection.take() {
            match Command::new("nmcli")
                .args(["connection", "delete", &con])
                .output()
                .await
            {
                Ok(out) if out.status.success() => {
                    info!(%con, "Cleaned up temporary Quick Share Wi-Fi connection");
                }
                Ok(out) => {
                    warn!(%con, err = %String::from_utf8_lossy(&out.stderr), "Failed to delete temporary Wi-Fi connection");
                }
                Err(err) => warn!(?err, "Failed to invoke nmcli for teardown"),
            }
        }
    }
}

#[allow(dead_code)]
fn generate_wpa2_passphrase() -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    let mut rng = rand::rng();
    (0..12)
        .map(|_| CHARS[rng.random_range(0..CHARS.len())] as char)
        .collect()
}

/// Probes `iw list` to detect Linux kernel driver support for Wi-Fi Direct (P2P) and Wi-Fi Aware (NAN).
pub async fn probe_wifi_p2p_and_nan() -> (bool, bool) {
    let Ok(out) = Command::new("iw").arg("list").output().await else {
        return (false, false);
    };
    if !out.status.success() {
        return (false, false);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let p2p = text.contains("P2P-client") || text.contains("P2P-GO");
    let nan = text.contains("NAN");
    (p2p, nan)
}

/// Starts a Wi-Fi Direct (P2P-GO) group via `wpa_cli` (`libbetocore::wifi_direct::create_group`).
#[allow(dead_code)]
pub async fn start_wifi_direct_group(ifname: &str) -> Result<()> {
    let out = Command::new("wpa_cli")
        .args(["-i", ifname, "p2p_group_add"])
        .output()
        .await
        .context("failed to invoke wpa_cli p2p_group_add")?;
    if !out.status.success() {
        bail!("wpa_cli p2p_group_add failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    info!(%ifname, "Started Wi-Fi Direct P2P-GO group");
    Ok(())
}

/// Removes an active Wi-Fi Direct P2P group (`libbetocore::wifi_direct::remove_group`).
#[allow(dead_code)]
pub async fn remove_wifi_direct_group(p2p_ifname: &str) {
    let _ = Command::new("wpa_cli")
        .args(["-i", p2p_ifname, "p2p_group_remove", p2p_ifname])
        .status()
        .await;
}
