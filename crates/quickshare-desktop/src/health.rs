use quickshare_core::QuickShareConfig;
use tracing::{info, warn};

/// Requirement tier for a Quick Share system capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    Required,
    Optional,
}

impl Requirement {
    pub fn tag(self) -> &'static str {
        match self {
            Requirement::Required => "REQUIRED",
            Requirement::Optional => "OPTIONAL",
        }
    }
}

/// Status of a single Quick Share capability check.
#[derive(Debug, Clone)]
pub struct CheckItem {
    pub name: &'static str,
    pub requirement: Requirement,
    pub ok: bool,
    pub detail: String,
}

/// Snapshot of all required and optional Quick Share system dependencies.
#[derive(Debug, Clone)]
pub struct HealthReport {
    pub items: Vec<CheckItem>,
    pub bluetooth_on: bool,
    pub wifi_available: bool,
    pub network_available: bool,
}

impl HealthReport {
    pub fn format_summary(&self) -> String {
        self.items
            .iter()
            .map(|item| {
                let icon = if item.ok { "OK" } else { "MISSING" };
                format!(
                    "[{}] {:<22} {:<7} — {}",
                    item.requirement.tag(),
                    item.name,
                    icon,
                    item.detail
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Runs startup/background checks for all required and optional Quick Share components.
pub async fn check_system_health(config: &QuickShareConfig) -> HealthReport {
    let mut items = Vec::new();

    // 1. [REQUIRED] Local Network / mDNS
    let network_available = check_network_up().await;
    items.push(CheckItem {
        name: "Network (mDNS/TCP)",
        requirement: Requirement::Required,
        ok: network_available,
        detail: if network_available {
            "Active IPv4 interface available".to_string()
        } else {
            "No active network interface; LAN transfers unavailable".to_string()
        },
    });

    // 2. [REQUIRED] Bluetooth Adapter
    let (bt_present, bluetooth_on) = check_bluetooth().await;
    items.push(CheckItem {
        name: "Bluetooth Adapter",
        requirement: Requirement::Required,
        ok: bt_present && bluetooth_on,
        detail: if !bt_present {
            "No Bluetooth adapter detected".to_string()
        } else if bluetooth_on {
            "Powered on".to_string()
        } else {
            "Bluetooth is off — kindly turn on Bluetooth".to_string()
        },
    });

    // 3. [OPTIONAL] Wi-Fi Adapter (for Wi-Fi Direct / Hotspot)
    let wifi_available = check_wifi_available().await;
    items.push(CheckItem {
        name: "Wi-Fi Adapter",
        requirement: Requirement::Optional,
        ok: wifi_available,
        detail: if wifi_available {
            "Wi-Fi connected/ready".to_string()
        } else {
            "Wi-Fi is not available (optional; needed for Wi-Fi Direct/Hotspot)".to_string()
        },
    });

    // 4. [OPTIONAL] Google Account (for Contacts-only visibility)
    items.push(CheckItem {
        name: "Google Account",
        requirement: Requirement::Optional,
        ok: config.google_account.is_some(),
        detail: match &config.google_account {
            Some(acc) => format!("Signed in as {}", acc.email),
            None => "Not signed in (optional; needed only for Contacts visibility)".to_string(),
        },
    });

    // 5. [OPTIONAL] Desktop Notifications & Dialogs
    #[cfg(target_os = "linux")]
    {
        let has_zenity = command_exists("zenity").await;
        items.push(CheckItem {
            name: "Desktop Dialogs",
            requirement: Requirement::Optional,
            ok: has_zenity,
            detail: if has_zenity {
                "zenity available".to_string()
            } else {
                "zenity not found (optional; prompts fall back to CLI)".to_string()
            },
        });

        let (p2p_ok, nan_ok) = crate::linux_wifi::probe_wifi_p2p_and_nan().await;
        items.push(CheckItem {
            name: "Wi-Fi Direct / Aware",
            requirement: Requirement::Optional,
            ok: p2p_ok || nan_ok,
            detail: format!(
                "P2P: {}, NAN: {}",
                if p2p_ok { "supported" } else { "unavailable" },
                if nan_ok { "supported" } else { "unavailable" }
            ),
        });
    }

    HealthReport {
        items,
        bluetooth_on,
        wifi_available,
        network_available,
    }
}

pub fn log_health_report(report: &HealthReport) {
    for item in &report.items {
        if item.ok {
            info!(
                "[{}] {} — OK ({})",
                item.requirement.tag(),
                item.name,
                item.detail
            );
        } else if item.requirement == Requirement::Required {
            warn!(
                "[{}] {} — {}",
                item.requirement.tag(),
                item.name,
                item.detail
            );
        } else {
            info!(
                "[{}] {} — {}",
                item.requirement.tag(),
                item.name,
                item.detail
            );
        }
    }
}

async fn check_network_up() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = tokio::process::Command::new("ip")
            .args(["-4", "addr", "show", "up"])
            .output()
            .await
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            return txt.lines().any(|l| l.contains("inet ") && !l.contains("127.0.0.1"));
        }
        true
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

async fn check_bluetooth() -> (bool, bool) {
    #[cfg(target_os = "linux")]
    {
        let Ok(conn) = zbus::Connection::system().await else {
            return (false, false);
        };
        let Ok(adapter) = zbus::Proxy::new(
            &conn,
            "org.bluez",
            "/org/bluez/hci0",
            "org.bluez.Adapter1",
        )
        .await
        else {
            return (false, false);
        };
        let powered = adapter
            .get_property::<bool>("Powered")
            .await
            .unwrap_or(false);
        (true, powered)
    }
    #[cfg(not(target_os = "linux"))]
    {
        (true, true)
    }
}

async fn check_wifi_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = tokio::process::Command::new("nmcli")
            .args(["-t", "-f", "TYPE,STATE", "device"])
            .output()
            .await
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            return txt
                .lines()
                .any(|l| l.starts_with("wifi:") && l.contains("connected"));
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

#[cfg(target_os = "linux")]
async fn command_exists(bin: &str) -> bool {
    tokio::process::Command::new("which")
        .arg(bin)
        .output()
        .await
        .is_ok_and(|o| o.status.success())
}
