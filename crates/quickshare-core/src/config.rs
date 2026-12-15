use crate::account::{GoogleAccount, TrustedContact, now_unix};
use anyhow::{Result, bail};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const EVERYONE_10_MIN_SECS: u64 = 10 * 60;

/// Device visibility mode matching Android & Windows Quick Share settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Visible to anyone nearby indefinitely.
    Everyone,
    /// Visible to anyone nearby for 10 minutes, then reverts to `fallback_visibility`.
    EveryoneFor10Minutes,
    /// Visible only to saved Google Contacts (requires Google sign-in).
    Contacts,
    /// Not advertising; can still initiate outgoing transfers.
    Hidden,
}

impl Visibility {
    pub fn label(self) -> &'static str {
        match self {
            Visibility::Everyone => "Everyone",
            Visibility::EveryoneFor10Minutes => "Everyone (10 min)",
            Visibility::Contacts => "Contacts",
            Visibility::Hidden => "No one (Hidden)",
        }
    }
}

/// Device type advertised in Quick Share EndpointInfo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum DeviceType {
    Unknown = 0,
    Phone = 1,
    Tablet = 2,
    Laptop = 3,
}

/// Persistent configuration modeled after Android & Windows Quick Share.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickShareConfig {
    pub device_name: String,
    pub endpoint_id: String,
    pub device_type: DeviceType,
    pub visibility: Visibility,
    #[serde(default = "default_fallback_visibility")]
    pub fallback_visibility: Visibility,
    #[serde(default)]
    pub everyone_expires_at_unix: Option<u64>,
    pub download_dir: PathBuf,
    pub listen_port: u16,
    #[serde(default)]
    pub google_client_id: Option<String>,
    #[serde(default)]
    pub google_account: Option<GoogleAccount>,
    #[serde(default)]
    pub trusted_contacts: Vec<TrustedContact>,
}

fn default_fallback_visibility() -> Visibility {
    Visibility::Hidden
}

/// Detects the OS hostname (`etc/hostname` / `hostname` / `COMPUTERNAME`) so each
/// machine advertises a distinct, recognizable Quick Share device name.
pub fn detect_system_device_name() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(raw) = std::fs::read_to_string("/etc/hostname") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    if let Ok(val) = std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    if let Ok(out) = std::process::Command::new("hostname").output()
        && out.status.success()
    {
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !name.is_empty() {
            return name;
        }
    }

    "QuickShare-PC".to_string()
}

impl Default for QuickShareConfig {
    fn default() -> Self {
        let hostname = detect_system_device_name();

        let download_dir = dirs::download_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Quick Share");

        Self {
            device_name: hostname,
            endpoint_id: generate_endpoint_id(),
            device_type: DeviceType::Laptop,
            visibility: Visibility::Everyone,
            fallback_visibility: Visibility::Hidden,
            everyone_expires_at_unix: None,
            download_dir,
            listen_port: 53602,
            google_client_id: None,
            google_account: None,
            trusted_contacts: Vec::new(),
        }
    }
}

impl QuickShareConfig {
    /// Returns the platform-appropriate config file path.
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("quickshare")
            .join("config.json")
    }

    /// Loads config from disk or writes and returns defaults if missing.
    pub fn load_or_default() -> Result<Self> {
        let path = Self::config_path();
        if path.exists() {
            let raw = std::fs::read_to_string(&path)?;
            let mut cfg: Self = serde_json::from_str(&raw)?;
            if cfg.endpoint_id.len() != 4 {
                cfg.endpoint_id = generate_endpoint_id();
            }
            if cfg.device_name == "QuickShare-PC" || cfg.device_name.trim().is_empty() {
                let detected = detect_system_device_name();
                if detected != "QuickShare-PC" {
                    cfg.device_name = detected;
                    let _ = cfg.save();
                }
            }
            let _ = cfg.check_everyone_expiry();
            return Ok(cfg);
        }
        let cfg = Self::default();
        cfg.save()?;
        Ok(cfg)
    }

    /// Persists the configuration to disk.
    pub fn save(&self) -> Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    /// Updates visibility, enforcing Google sign-in for `Contacts` and starting
    /// the 10-minute timer for `EveryoneFor10Minutes`.
    pub fn set_visibility(&mut self, vis: Visibility) -> Result<()> {
        self.set_visibility_at(vis, now_unix())
    }

    pub fn set_visibility_at(&mut self, vis: Visibility, now: u64) -> Result<()> {
        match vis {
            Visibility::Contacts => {
                if self.google_account.is_none() {
                    bail!("Google account sign-in is required for Contacts visibility");
                }
                self.visibility = Visibility::Contacts;
                self.fallback_visibility = Visibility::Contacts;
                self.everyone_expires_at_unix = None;
            }
            Visibility::EveryoneFor10Minutes => {
                if self.visibility != Visibility::Everyone
                    && self.visibility != Visibility::EveryoneFor10Minutes
                {
                    self.fallback_visibility = self.visibility;
                } else {
                    self.fallback_visibility = if self.google_account.is_some() {
                        Visibility::Contacts
                    } else {
                        Visibility::Hidden
                    };
                }
                self.visibility = Visibility::EveryoneFor10Minutes;
                self.everyone_expires_at_unix = Some(now + EVERYONE_10_MIN_SECS);
            }
            Visibility::Everyone => {
                self.visibility = Visibility::Everyone;
                self.everyone_expires_at_unix = None;
            }
            Visibility::Hidden => {
                self.visibility = Visibility::Hidden;
                self.fallback_visibility = Visibility::Hidden;
                self.everyone_expires_at_unix = None;
            }
        }
        Ok(())
    }

    /// Checks whether `EveryoneFor10Minutes` has expired; if so, reverts to `fallback_visibility`.
    pub fn check_everyone_expiry(&mut self) -> Option<Visibility> {
        self.check_everyone_expiry_at(now_unix())
    }

    pub fn check_everyone_expiry_at(&mut self, now: u64) -> Option<Visibility> {
        if self.visibility == Visibility::EveryoneFor10Minutes
            && let Some(expires_at) = self.everyone_expires_at_unix
            && now >= expires_at
        {
            let target = match self.fallback_visibility {
                Visibility::Contacts if self.google_account.is_some() => Visibility::Contacts,
                _ => Visibility::Hidden,
            };
            self.visibility = target;
            self.everyone_expires_at_unix = None;
            return Some(target);
        }
        None
    }

    /// Remaining seconds for `EveryoneFor10Minutes`, if active.
    pub fn everyone_remaining_secs(&self) -> Option<u64> {
        if self.visibility == Visibility::EveryoneFor10Minutes {
            self.everyone_expires_at_unix
                .map(|exp| exp.saturating_sub(now_unix()))
        } else {
            None
        }
    }
}

/// Generates a 4-character alphanumeric endpoint ID as used by Nearby/Quick Share.
pub fn generate_endpoint_id() -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::rng();
    (0..4)
        .map(|_| CHARSET[rng.random_range(0..CHARSET.len())] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contacts_requires_google_account() {
        let mut cfg = QuickShareConfig::default();
        assert!(cfg.set_visibility_at(Visibility::Contacts, 1000).is_err());
    }

    #[test]
    fn everyone_10_min_reverts_after_expiry() {
        let mut cfg = QuickShareConfig::default();
        cfg.visibility = Visibility::Hidden;
        cfg.set_visibility_at(Visibility::EveryoneFor10Minutes, 1000)
            .unwrap();
        assert_eq!(cfg.visibility, Visibility::EveryoneFor10Minutes);
        assert!(cfg.check_everyone_expiry_at(1599).is_none());
        assert_eq!(
            cfg.check_everyone_expiry_at(1600),
            Some(Visibility::Hidden)
        );
        assert_eq!(cfg.visibility, Visibility::Hidden);
    }
}
