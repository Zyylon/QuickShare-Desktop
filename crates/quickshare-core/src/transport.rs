use crate::proto::{
    self, BandwidthUpgradeNegotiationFrame, ClientIntroduction, OfflineFrame, UpgradePathInfo,
    V1Frame, WifiDirectCredentials, WifiHotspotCredentials, frame_type, medium,
    upgrade_event_type,
};
use crate::protocol::{read_offline_frame, write_offline_frame};
use anyhow::{Context, Result, bail};
use tokio::net::TcpStream;

/// Supported transport mediums for Quick Share's multi-stage upgrade pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportMedium {
    BluetoothBle,
    BluetoothRfcomm,
    WifiLan,
    WifiDirect,
    WifiHotspot,
}

/// Credentials for an upgraded direct Wi-Fi link (Wi-Fi Direct P2P or temporary SoftAP).
#[derive(Debug, Clone)]
pub struct DirectWifiLink {
    pub medium: TransportMedium,
    pub ssid: String,
    pub password: String,
    pub gateway: String,
    pub port: u16,
    pub frequency_mhz: i32,
}

/// Builds a `BANDWIDTH_UPGRADE_NEGOTIATION` `UPGRADE_PATH_AVAILABLE` frame for a direct Wi-Fi link.
pub fn build_upgrade_path_frame(link: &DirectWifiLink) -> OfflineFrame {
    let info = match link.medium {
        TransportMedium::WifiDirect => UpgradePathInfo {
            medium: Some(medium::WIFI_DIRECT),
            wifi_direct_credentials: Some(WifiDirectCredentials {
                ssid: Some(link.ssid.clone()),
                password: Some(link.password.clone()),
                port: Some(link.port as i32),
                frequency: Some(link.frequency_mhz),
                gateway: Some(link.gateway.clone()),
            }),
            supports_client_introduction_ack: Some(true),
            ..Default::default()
        },
        _ => UpgradePathInfo {
            medium: Some(medium::WIFI_HOTSPOT),
            wifi_hotspot_credentials: Some(WifiHotspotCredentials {
                ssid: Some(link.ssid.clone()),
                password: Some(link.password.clone()),
                port: Some(link.port as i32),
                gateway: Some(link.gateway.clone()),
                frequency: Some(link.frequency_mhz),
            }),
            supports_client_introduction_ack: Some(true),
            ..Default::default()
        },
    };

    OfflineFrame {
        version: Some(1),
        v1: Some(V1Frame {
            r#type: Some(frame_type::BANDWIDTH_UPGRADE_NEGOTIATION),
            bandwidth_upgrade_negotiation: Some(BandwidthUpgradeNegotiationFrame {
                event_type: Some(upgrade_event_type::UPGRADE_PATH_AVAILABLE),
                upgrade_path_info: Some(info),
                client_introduction: None,
            }),
            ..Default::default()
        }),
    }
}

/// Connects to a peer's `WifiLanSocket` upgrade offer and sends `CLIENT_INTRODUCTION`.
pub async fn connect_wifi_lan_upgrade(
    ip_bytes: &[u8],
    port: u16,
    own_endpoint_id: &str,
) -> Result<TcpStream> {
    let ip: std::net::IpAddr = if ip_bytes.len() == 4 {
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(
            ip_bytes[0],
            ip_bytes[1],
            ip_bytes[2],
            ip_bytes[3],
        ))
    } else if ip_bytes.len() == 16 {
        let octets: [u8; 16] = ip_bytes.try_into()?;
        std::net::IpAddr::V6(std::net::Ipv6Addr::from(octets))
    } else {
        bail!("invalid WifiLanSocket IP length: {}", ip_bytes.len());
    };
    let mut stream = TcpStream::connect((ip, port)).await?;
    send_client_introduction(&mut stream, own_endpoint_id).await?;
    Ok(stream)
}

/// Sends `CLIENT_INTRODUCTION` over the newly established high-bandwidth TCP stream.
pub async fn send_client_introduction(stream: &mut TcpStream, endpoint_id: &str) -> Result<()> {
    let frame = OfflineFrame {
        version: Some(1),
        v1: Some(V1Frame {
            r#type: Some(frame_type::BANDWIDTH_UPGRADE_NEGOTIATION),
            bandwidth_upgrade_negotiation: Some(BandwidthUpgradeNegotiationFrame {
                event_type: Some(upgrade_event_type::CLIENT_INTRODUCTION),
                upgrade_path_info: None,
                client_introduction: Some(ClientIntroduction {
                    endpoint_id: Some(endpoint_id.to_string()),
                    supports_disconnection_acknowledgement: Some(true),
                }),
            }),
            ..Default::default()
        }),
    };
    write_offline_frame(stream, &frame).await
}

/// Reads and validates a `CLIENT_INTRODUCTION` from an upgraded TCP connection.
pub async fn expect_client_introduction(stream: &mut TcpStream) -> Result<String> {
    let frame = read_offline_frame(stream).await?;
    let neg = frame
        .v1
        .and_then(|v| v.bandwidth_upgrade_negotiation)
        .context("expected BANDWIDTH_UPGRADE_NEGOTIATION frame")?;
    if neg.event_type != Some(upgrade_event_type::CLIENT_INTRODUCTION) {
        bail!("expected CLIENT_INTRODUCTION, got {:?}", neg.event_type);
    }
    let id = neg
        .client_introduction
        .and_then(|c| c.endpoint_id)
        .context("CLIENT_INTRODUCTION missing endpoint_id")?;
    Ok(id)
}

/// Sends `LAST_WRITE_TO_PRIOR_CHANNEL` before switching to the upgraded socket.
pub async fn send_last_write_prior_channel(stream: &mut TcpStream) -> Result<()> {
    let frame = OfflineFrame {
        version: Some(1),
        v1: Some(V1Frame {
            r#type: Some(proto::frame_type::BANDWIDTH_UPGRADE_NEGOTIATION),
            bandwidth_upgrade_negotiation: Some(BandwidthUpgradeNegotiationFrame {
                event_type: Some(upgrade_event_type::LAST_WRITE_TO_PRIOR_CHANNEL),
                upgrade_path_info: None,
                client_introduction: None,
            }),
            ..Default::default()
        }),
    };
    write_offline_frame(stream, &frame).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    #[test]
    fn upgrade_path_frame_roundtrip() {
        let link = DirectWifiLink {
            medium: TransportMedium::WifiDirect,
            ssid: "DIRECT-QS-AB12".into(),
            password: "secretpassword123".into(),
            gateway: "192.168.49.1".into(),
            port: 42787,
            frequency_mhz: 5180,
        };
        let frame = build_upgrade_path_frame(&link);
        let bytes = frame.encode_to_vec();
        let decoded = OfflineFrame::decode(bytes.as_slice()).unwrap();
        let neg = decoded.v1.unwrap().bandwidth_upgrade_negotiation.unwrap();
        assert_eq!(neg.event_type, Some(upgrade_event_type::UPGRADE_PATH_AVAILABLE));
        let creds = neg.upgrade_path_info.unwrap().wifi_direct_credentials.unwrap();
        assert_eq!(creds.ssid.as_deref(), Some("DIRECT-QS-AB12"));
        assert_eq!(creds.port, Some(42787));
    }
}
