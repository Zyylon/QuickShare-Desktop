use crate::config::{DeviceType, QuickShareConfig, Visibility};
use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
#[cfg(target_os = "linux")]
use mdns_sd::IfKind;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use std::net::IpAddr;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

/// Official Quick Share / Nearby Share mDNS service type.
pub const QUICKSHARE_MDNS_TYPE: &str = "_FC9F5ED42C8A._tcp.local.";

/// A nearby Quick Share device discovered over mDNS.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DiscoveredDevice {
    pub endpoint_id: String,
    pub device_name: String,
    pub device_type: DeviceType,
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    pub fullname: String,
}

/// Encodes the Quick Share mDNS service instance name (URL-safe base64 without padding).
///
/// Format (10 bytes):
/// - byte 0: `0x23` (version = 1, PCP = 3)
/// - bytes 1..5: 4-byte ASCII `endpoint_id`
/// - bytes 5..8: 3-byte `NearbySharing` service ID hash (`0xFC, 0x9F, 0x5E`)
/// - bytes 8..10: `0x00, 0x00`
pub fn encode_mdns_instance_name(endpoint_id: &str, _device_type: DeviceType) -> String {
    let mut buf = Vec::with_capacity(10);
    buf.push(0x23);
    let id_bytes = endpoint_id.as_bytes();
    for i in 0..4 {
        buf.push(*id_bytes.get(i).unwrap_or(&b'0'));
    }
    buf.extend_from_slice(&[0xFC, 0x9F, 0x5E, 0x00, 0x00]);
    URL_SAFE_NO_PAD.encode(buf)
}

/// Encodes raw `EndpointInfo` bytes (`flags` + 16-byte salt + `name_len` + UTF-8 `device_name`).
pub fn encode_endpoint_info_bytes(device_name: &str, device_type: DeviceType) -> Vec<u8> {
    let name_bytes = device_name.as_bytes();
    let name_len = name_bytes.len().min(255) as u8;
    let mut buf = Vec::with_capacity(20 + name_bytes.len());
    let flags = ((device_type as u8) & 0x07) << 1;
    buf.push(flags);
    buf.extend_from_slice(&[0u8; 16]);
    buf.push(name_len);
    buf.extend_from_slice(&name_bytes[..name_len as usize]);
    buf
}

/// Encodes the Quick Share TXT `n` record (EndpointInfo).
pub fn encode_endpoint_info_txt(device_name: &str, device_type: DeviceType) -> String {
    URL_SAFE_NO_PAD.encode(encode_endpoint_info_bytes(device_name, device_type))
}

/// Decodes raw `EndpointInfo` bytes into `(device_type, device_name)` when present.
pub fn decode_endpoint_info_bytes(bytes: &[u8]) -> Option<(DeviceType, String)> {
    if bytes.len() < 18 {
        return None;
    }
    let dt = match (bytes[0] >> 1) & 0x07 {
        1 => DeviceType::Phone,
        2 => DeviceType::Tablet,
        3 => DeviceType::Laptop,
        _ => DeviceType::Unknown,
    };
    let name_len = bytes[17] as usize;
    if bytes.len() < 18 + name_len {
        return None;
    }
    let name = String::from_utf8_lossy(&bytes[18..18 + name_len]).to_string();
    Some((dt, name))
}

/// Decodes the TXT `n` record back into `(device_type, device_name)` when present.
pub fn decode_endpoint_info_txt(encoded: &str) -> Option<(DeviceType, String)> {
    let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    decode_endpoint_info_bytes(&bytes)
}

/// Manages mDNS advertising and discovery for Quick Share.
pub struct DiscoveryManager {
    daemon: ServiceDaemon,
    registered_fullname: Option<String>,
    registered_airdrop_fullname: Option<String>,
}

impl DiscoveryManager {
    pub fn new() -> Result<Self> {
        let daemon = ServiceDaemon::new().context("failed to start mDNS daemon")?;
        // Prevent Docker / virtual bridge IPs (e.g. 172.17.0.1) from leaking into mDNS A records.
        #[cfg(target_os = "linux")]
        if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name == "lo"
                    || name.starts_with("docker")
                    || name.starts_with("br-")
                    || name.starts_with("veth")
                    || name.starts_with("virbr")
                {
                    let _ = daemon.disable_interface(IfKind::Name(name));
                }
            }
        }
        Ok(Self {
            daemon,
            registered_fullname: None,
            registered_airdrop_fullname: None,
        })
    }

    /// Registers or unregisters the local Quick Share mDNS service based on visibility.
    pub fn update_advertising(&mut self, config: &QuickShareConfig, port: u16) -> Result<()> {
        if let Some(fullname) = self.registered_fullname.take() {
            let _ = self.daemon.unregister(&fullname);
        }

        if config.visibility == Visibility::Hidden {
            info!("Quick Share visibility is Hidden; mDNS advertising paused");
            return Ok(());
        }

        let instance_name = encode_mdns_instance_name(&config.endpoint_id, config.device_type);
        let txt_n = encode_endpoint_info_txt(&config.device_name, config.device_type);
        let host_label = format!("{}.local.", config.endpoint_id);

        let mut properties = HashMap::new();
        properties.insert("n".to_string(), txt_n);

        let service_info = ServiceInfo::new(
            QUICKSHARE_MDNS_TYPE,
            &instance_name,
            &host_label,
            "",
            port,
            properties,
        )?
        .enable_addr_auto();

        let fullname = service_info.get_fullname().to_string();
        self.daemon.register(service_info)?;
        self.registered_fullname = Some(fullname.clone());
        info!(%fullname, port, "Advertising Quick Share over mDNS");
        Ok(())
    }

    /// Registers or unregisters `_airdrop._tcp.local.` for iOS AirDrop / Mosey compatibility.
    pub fn update_airdrop_advertising(&mut self, config: &QuickShareConfig, port: u16) -> Result<()> {
        if let Some(fullname) = self.registered_airdrop_fullname.take() {
            let _ = self.daemon.unregister(&fullname);
        }
        if config.visibility == Visibility::Hidden {
            return Ok(());
        }
        let instance_name = format!("{}-{}", config.endpoint_id, config.device_name);
        let host_label = format!("{}.local.", config.endpoint_id);
        let mut properties = HashMap::new();
        properties.insert(
            "flags".to_string(),
            crate::airdrop::AIRDROP_CAPABILITY_FLAGS.to_string(),
        );
        let service_info = ServiceInfo::new(
            crate::airdrop::AIRDROP_SERVICE_TYPE,
            &instance_name,
            &host_label,
            "",
            port,
            properties,
        )?
        .enable_addr_auto();
        let fullname = service_info.get_fullname().to_string();
        self.daemon.register(service_info)?;
        self.registered_airdrop_fullname = Some(fullname.clone());
        info!(%fullname, port, "Advertising AirDrop (_airdrop._tcp) over mDNS");
        Ok(())
    }

    /// Starts browsing for nearby Quick Share and AirDrop devices and sends updates over `tx`.
    pub fn start_browsing(
        &self,
        own_endpoint_id: String,
        tx: mpsc::Sender<DiscoveryEvent>,
    ) -> Result<()> {
        let ad_receiver = self.daemon.browse(crate::airdrop::AIRDROP_SERVICE_TYPE)?;
        let ad_tx = tx.clone();
        let own_prefix = format!("{own_endpoint_id}-");
        std::thread::spawn(move || {
            while let Ok(event) = ad_receiver.recv() {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let instance = info
                            .get_fullname()
                            .split('.')
                            .next()
                            .unwrap_or_default();
                        if instance.starts_with(&own_prefix) {
                            continue;
                        }
                        let dev = DiscoveredDevice {
                            endpoint_id: instance.chars().take(12).collect(),
                            device_name: instance.to_string(),
                            device_type: DeviceType::Phone,
                            addresses: info.get_addresses().iter().copied().collect(),
                            port: info.get_port(),
                            fullname: info.get_fullname().to_string(),
                        };
                        let _ = ad_tx.blocking_send(DiscoveryEvent::Found(dev));
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        let _ = ad_tx.blocking_send(DiscoveryEvent::Lost(fullname));
                    }
                    _ => {}
                }
            }
        });

        let receiver = self.daemon.browse(QUICKSHARE_MDNS_TYPE)?;
        std::thread::spawn(move || {
            while let Ok(event) = receiver.recv() {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let instance = info
                            .get_fullname()
                            .split('.')
                            .next()
                            .unwrap_or_default();

                        let endpoint_id = URL_SAFE_NO_PAD
                            .decode(instance)
                            .ok()
                            .and_then(|b| {
                                if b.len() >= 5 {
                                    Some(String::from_utf8_lossy(&b[1..5]).to_string())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_else(|| instance.chars().take(4).collect());

                        if endpoint_id == own_endpoint_id {
                            continue;
                        }

                        let raw_n = info.get_property_val_str("n");
                        let (device_type, device_name) = raw_n
                            .and_then(decode_endpoint_info_txt)
                            .unwrap_or((DeviceType::Unknown, format!("Device ({endpoint_id})")));

                        let device = DiscoveredDevice {
                            endpoint_id,
                            device_name,
                            device_type,
                            addresses: info.get_addresses().iter().copied().collect(),
                            port: info.get_port(),
                            fullname: info.get_fullname().to_string(),
                        };
                        info!(?device, ?raw_n, "Resolved Quick Share peer");
                        if tx.blocking_send(DiscoveryEvent::Found(device)).is_err() {
                            break;
                        }
                    }
                    ServiceEvent::ServiceRemoved(_ty, fullname) => {
                        if tx.blocking_send(DiscoveryEvent::Lost(fullname)).is_err() {
                            break;
                        }
                    }
                    other => {
                        debug!(?other, "mDNS browse event");
                    }
                }
            }
            warn!("mDNS browse loop exited");
        });
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub enum DiscoveryEvent {
    Found(DiscoveredDevice),
    Lost(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_info_roundtrip() {
        let encoded = encode_endpoint_info_txt("Ubuntu-Desktop", DeviceType::Laptop);
        let (dt, name) = decode_endpoint_info_txt(&encoded).expect("should decode");
        assert_eq!(dt, DeviceType::Laptop);
        assert_eq!(name, "Ubuntu-Desktop");

        let raw = encode_endpoint_info_bytes("Waleed's Pixel 10 Pro XL", DeviceType::Phone);
        let (dt2, name2) = decode_endpoint_info_bytes(&raw).expect("should decode raw");
        assert_eq!(dt2, DeviceType::Phone);
        assert_eq!(name2, "Waleed's Pixel 10 Pro XL");
    }

    #[test]
    fn mdns_instance_name_encodes_endpoint_id() {
        let name = encode_mdns_instance_name("AB12", DeviceType::Laptop);
        let raw = URL_SAFE_NO_PAD.decode(name).unwrap();
        assert_eq!(&raw[1..5], b"AB12");
    }
}
