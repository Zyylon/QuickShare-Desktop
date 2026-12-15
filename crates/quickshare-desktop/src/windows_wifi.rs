use anyhow::{Context, Result, bail};
use quickshare_core::transport::{DirectWifiLink, TransportMedium};
use rand::Rng;
use tokio::process::Command;

/// Manages temporary Wi-Fi Direct / HostedNetwork SoftAP links on Windows.
pub struct WindowsDirectWifi {
    active: bool,
}

impl WindowsDirectWifi {
    pub fn new() -> Self {
        Self { active: false }
    }

    /// Starts a temporary Windows SoftAP (`netsh wlan`) for direct Quick Share transfer.
    pub async fn start_hotspot(&mut self, endpoint_id: &str, port: u16) -> Result<DirectWifiLink> {
        let ssid = format!("DIRECT-QS-{endpoint_id}");
        let password = generate_passphrase();

        let cfg = Command::new("netsh")
            .args([
                "wlan",
                "set",
                "hostednetwork",
                "mode=allow",
                &format!("ssid={ssid}"),
                &format!("key={password}"),
            ])
            .output()
            .await
            .context("failed to configure Windows hostednetwork")?;

        if !cfg.status.success() {
            bail!(
                "netsh set hostednetwork failed: {}",
                String::from_utf8_lossy(&cfg.stderr)
            );
        }

        let start = Command::new("netsh")
            .args(["wlan", "start", "hostednetwork"])
            .output()
            .await
            .context("failed to start Windows hostednetwork")?;

        if !start.status.success() {
            bail!(
                "netsh start hostednetwork failed: {}",
                String::from_utf8_lossy(&start.stderr)
            );
        }

        self.active = true;
        Ok(DirectWifiLink {
            medium: TransportMedium::WifiHotspot,
            ssid,
            password,
            gateway: "192.168.137.1".to_string(),
            port,
            frequency_mhz: 2437,
        })
    }

    pub async fn teardown(&mut self) {
        if self.active {
            let _ = Command::new("netsh")
                .args(["wlan", "stop", "hostednetwork"])
                .output()
                .await;
            self.active = false;
        }
    }
}

fn generate_passphrase() -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    let mut rng = rand::rng();
    (0..12)
        .map(|_| CHARS[rng.random_range(0..CHARS.len())] as char)
        .collect()
}
