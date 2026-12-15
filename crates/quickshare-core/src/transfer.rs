use crate::config::QuickShareConfig;
use crate::discovery::{DiscoveredDevice, decode_endpoint_info_bytes, encode_endpoint_info_bytes};
use crate::proto::{
    ConnectionRequestFrame, ConnectionResponseFrame, FileMetadata, IntroductionFrame, OfflineFrame, PairedKeyEncryptionFrame, PairedKeyResultFrame, PayloadChunk, PayloadHeader,
    PayloadTransferFrame, SharingConnectionResponseFrame, SharingFrame, SharingV1Frame, V1Frame,
    chunk_flags, frame_type, packet_type, payload_type, sharing_frame_type,
    sharing_response_status,
};
use crate::protocol::{
    FileOffer, perform_ukey2_handshake, read_encrypted_offline_frame,
    read_encrypted_sharing_frame, read_offline_frame, write_encrypted_offline_frame,
    write_encrypted_sharing_frame, write_offline_frame,
};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::fs::{self, File};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tracing::{error, info, warn};

const CHUNK_SIZE: usize = 64 * 1024;

/// Incoming transfer prompt delivered to the desktop UI (tray / notification).
#[derive(Debug)]
pub struct IncomingTransferPrompt {
    pub sender_name: String,
    pub sender_id: String,
    pub pin_code: String,
    pub files: Vec<FileOffer>,
    pub decision_tx: oneshot::Sender<bool>,
}

/// Progress/status events emitted by the transfer engine.
#[derive(Debug, Clone)]
pub enum TransferEvent {
    IncomingCompleted {
        sender_name: String,
        saved_paths: Vec<PathBuf>,
    },
    IncomingDeclined {
        sender_name: String,
    },
    OutgoingProgress {
        file_name: String,
        bytes_sent: u64,
        total_bytes: u64,
    },
    OutgoingCompleted {
        target_name: String,
        file_count: usize,
    },
    Error(String),
}

/// Starts the Quick Share TCP listener and returns the bound port.
pub async fn start_receiver(
    config: QuickShareConfig,
    prompt_tx: mpsc::Sender<IncomingTransferPrompt>,
    event_tx: mpsc::Sender<TransferEvent>,
) -> Result<u16> {
    let listener = match TcpListener::bind(("0.0.0.0", config.listen_port)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind(("0.0.0.0", 0))
            .await
            .context("failed to bind Quick Share TCP listener")?,
    };
    let local_port = listener.local_addr()?.port();
    info!(port = local_port, "Quick Share TCP receiver listening");

    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, addr)) => {
                    info!(%addr, "Accepted incoming Quick Share connection");
                    let cfg = config.clone();
                    let p_tx = prompt_tx.clone();
                    let e_tx = event_tx.clone();
                    tokio::spawn(async move {
                        if let Err(err) =
                            handle_incoming_stream(stream, cfg, p_tx, e_tx.clone()).await
                        {
                            warn!(?err, "Incoming transfer session ended with error");
                            let _ = e_tx.send(TransferEvent::Error(err.to_string())).await;
                        }
                    });
                }
                Err(err) => {
                    error!(?err, "TCP accept failed");
                    break;
                }
            }
        }
    });

    Ok(local_port)
}

/// Handles an incoming Quick Share transfer over any stream (TCP, Wi-Fi Direct, or Bluetooth RFCOMM).
pub async fn handle_incoming_stream<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    config: QuickShareConfig,
    prompt_tx: mpsc::Sender<IncomingTransferPrompt>,
    event_tx: mpsc::Sender<TransferEvent>,
) -> Result<()> {
    // 1. Nearby Connections ConnectionRequest
    let req_frame = read_offline_frame(&mut stream).await?;
    let conn_req = req_frame
        .v1
        .and_then(|v| v.connection_request)
        .context("expected ConnectionRequest OfflineFrame")?;
    let sender_id = conn_req.endpoint_id.unwrap_or_else(|| "????".to_string());
    let sender_name = conn_req
        .endpoint_info
        .as_deref()
        .and_then(decode_endpoint_info_bytes)
        .or_else(|| {
            conn_req
                .endpoint_name
                .as_deref()
                .and_then(decode_endpoint_info_bytes)
        })
        .map(|(_, name)| name)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            conn_req
                .endpoint_name
                .map(|b| String::from_utf8_lossy(&b).trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Device ({sender_id})"))
        });

    // 2. UKEY2 handshake
    let keys = perform_ukey2_handshake(&mut stream, false).await?;
    tracing::debug!(pin = %keys.pin_code, "Step 2 complete: UKEY2 handshake succeeded");

    // 3. Nearby Connections ConnectionResponse (both sides exchange plaintext ConnectionResponse
    //    before switching the channel to D2DConnectionContextV1 encrypted frames).
    write_offline_frame(
        &mut stream,
        &OfflineFrame {
            version: Some(1),
            v1: Some(V1Frame {
                r#type: Some(frame_type::CONNECTION_RESPONSE),
                connection_response: Some(ConnectionResponseFrame {
                    status: Some(0),
                    handshake_data: None,
                    response: Some(1), // ACCEPT
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    loop {
        let peer_resp = read_offline_frame(&mut stream).await?;
        tracing::debug!(?peer_resp, "Step 3: received frame while awaiting peer ConnectionResponse");
        let Some(v1) = peer_resp.v1 else { continue };
        match v1.r#type {
            Some(frame_type::CONNECTION_RESPONSE) => {
                let accepted = v1
                    .connection_response
                    .and_then(|c| c.response)
                    .unwrap_or(0)
                    == 1;
                if !accepted {
                    bail!("peer rejected Nearby ConnectionResponse");
                }
                break;
            }
            Some(frame_type::DISCONNECTION) => bail!("peer sent DISCONNECTION during handshake"),
            _ => continue,
        }
    }
    tracing::debug!("Step 3 complete: both sides exchanged ConnectionResponse(ACCEPT)");

    // 4. Both sides are now on the encrypted D2D channel; send our PairedKeyEncryption
    //    and read the peer's PairedKeyEncryption / Introduction.
    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        1,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::PAIRED_KEY_ENCRYPTION),
                paired_key_encryption: Some(PairedKeyEncryptionFrame {
                    signed_data: Some(vec![0u8; 72]),
                    secret_id_hash: Some(vec![0u8; 6]),
                    optional_signed_data: None,
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    let first_sharing = read_encrypted_sharing_frame(&mut stream, &keys).await?;
    let intro_frame = match first_sharing.v1.as_ref().and_then(|v| v.r#type) {
        Some(sharing_frame_type::PAIRED_KEY_ENCRYPTION) => {
            write_encrypted_sharing_frame(
                &mut stream,
                &keys,
                2,
                &SharingFrame {
                    version: Some(1),
                    v1: Some(SharingV1Frame {
                        r#type: Some(sharing_frame_type::PAIRED_KEY_RESULT),
                        paired_key_result: Some(PairedKeyResultFrame { status: Some(4) }),
                        ..Default::default()
                    }),
                },
            )
            .await?;

            // Expect PairedKeyResult, then IntroductionFrame
            let next = read_encrypted_sharing_frame(&mut stream, &keys).await?;
            if next.v1.as_ref().and_then(|v| v.r#type) == Some(sharing_frame_type::PAIRED_KEY_RESULT) {
                read_encrypted_sharing_frame(&mut stream, &keys).await?
            } else {
                next
            }
        }
        _ => first_sharing,
    };

    let intro = intro_frame
        .v1
        .and_then(|v| v.introduction)
        .context("expected Sharing IntroductionFrame")?;

    let mut parent_folders: HashMap<i64, String> = HashMap::new();
    let mut files: Vec<FileOffer> = intro
        .file_metadata
        .into_iter()
        .enumerate()
        .map(|(idx, f)| {
            let pid = f.payload_id.unwrap_or(idx as i64 + 100);
            if let Some(pf) = f.parent_folder.filter(|s| !s.trim().is_empty()) {
                parent_folders.insert(pid, pf);
            }
            FileOffer {
                file_id: pid,
                name: f.name.unwrap_or_else(|| format!("file_{idx}")),
                size: f.size.unwrap_or(0).max(0) as u64,
                mime_type: f
                    .mime_type
                    .unwrap_or_else(|| "application/octet-stream".to_string()),
            }
        })
        .collect();
    for (idx, t) in intro.text_metadata.into_iter().enumerate() {
        let title = t
            .text_title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Shared_Text_{idx}"));
        files.push(FileOffer {
            file_id: t.payload_id.unwrap_or(idx as i64 + 1000),
            name: format!("{title}.txt"),
            size: t.size.unwrap_or(0).max(0) as u64,
            mime_type: "text/plain".to_string(),
        });
    }
    for (idx, w) in intro.wifi_credentials_metadata.into_iter().enumerate() {
        let ssid = w
            .ssid
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Network_{idx}"));
        files.push(FileOffer {
            file_id: w.payload_id.unwrap_or(idx as i64 + 2000),
            name: format!("WiFi_{ssid}.txt"),
            size: 0,
            mime_type: "text/plain".to_string(),
        });
    }

    // 5. Prompt desktop UI for user consent
    let (decision_tx, decision_rx) = oneshot::channel();
    prompt_tx
        .send(IncomingTransferPrompt {
            sender_name: sender_name.clone(),
            sender_id,
            pin_code: keys.pin_code.clone(),
            files: files.clone(),
            decision_tx,
        })
        .await
        .context("UI prompt channel closed")?;

    let accepted = decision_rx.await.unwrap_or(false);
    let status = if accepted {
        sharing_response_status::ACCEPT
    } else {
        sharing_response_status::REJECT
    };

    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        3,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::RESPONSE),
                connection_response: Some(SharingConnectionResponseFrame {
                    status: Some(status),
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    if !accepted {
        let _ = event_tx
            .send(TransferEvent::IncomingDeclined { sender_name })
            .await;
        return Ok(());
    }

    // 6. Receive encrypted PayloadTransfer file chunks
    fs::create_dir_all(&config.download_dir).await?;
    let mut open_files: HashMap<i64, (PathBuf, File)> = HashMap::new();
    for offer in &files {
        let safe_name = sanitize_filename(&offer.name);
        let target_dir = if let Some(rel) = parent_folders.get(&offer.file_id) {
            let safe_rel = sanitize_relative_dir(rel);
            let sub = config.download_dir.join(safe_rel);
            fs::create_dir_all(&sub).await?;
            sub
        } else {
            config.download_dir.clone()
        };
        let dest = unique_path(&target_dir, &safe_name);
        let file = File::create(&dest).await?;
        open_files.insert(offer.file_id, (dest, file));
    }

    let mut saved_paths = Vec::new();
    while saved_paths.len() < files.len() {
        let frame = read_encrypted_offline_frame(&mut stream, &keys).await?;
        let Some(v1) = frame.v1 else { continue };
        match v1.r#type {
            Some(frame_type::DISCONNECTION) => break,
            Some(frame_type::KEEP_ALIVE) => {
                let seq = v1.keep_alive.and_then(|k| k.seq_num);
                let ack = OfflineFrame {
                    version: Some(1),
                    v1: Some(V1Frame {
                        r#type: Some(frame_type::KEEP_ALIVE),
                        keep_alive: Some(crate::proto::KeepAliveFrame {
                            ack: Some(true),
                            seq_num: seq,
                        }),
                        ..Default::default()
                    }),
                };
                let _ = write_encrypted_offline_frame(&mut stream, &keys, &ack).await;
                continue;
            }
            Some(frame_type::BANDWIDTH_UPGRADE_NEGOTIATION) => {
                if let Some(bw) = v1.bandwidth_upgrade_negotiation
                    && let Some(info_frame) = bw.upgrade_path_info
                {
                    if let Some(lan) = info_frame.wifi_lan_socket
                        && let (Some(ip_bytes), Some(up_port)) = (lan.ip_address, lan.wifi_port)
                        && up_port > 0
                    {
                        let eid = config.endpoint_id.clone();
                        match crate::transport::connect_wifi_lan_upgrade(
                            &ip_bytes,
                            up_port as u16,
                            &eid,
                        )
                        .await
                        {
                            Ok(_upgraded) => {
                                info!(port = up_port, "Connected WifiLanSocket bandwidth upgrade");
                            }
                            Err(err) => {
                                warn!(?err, port = up_port, "WifiLanSocket upgrade connect failed");
                            }
                        }
                    } else if let Some(hs) = info_frame.wifi_hotspot_credentials {
                        info!(
                            ssid = %hs.ssid.unwrap_or_default(),
                            port = hs.port.unwrap_or(0),
                            "Peer offered WifiHotspotCredentials bandwidth upgrade"
                        );
                    }
                }
                continue;
            }
            _ => {}
        }
        let Some(pt) = v1.payload_transfer else {
            continue;
        };
        if pt.packet_type == Some(packet_type::CONTROL) {
            if let Some(ctrl) = pt.control_message
                && ctrl.event == Some(2)
            {
                let payload_id = pt.payload_header.as_ref().and_then(|h| h.id).unwrap_or(-1);
                if let Some((path, file)) = open_files.remove(&payload_id) {
                    drop(file);
                    let _ = fs::remove_file(path).await;
                }
                bail!("sender cancelled the transfer");
            }
            continue;
        }
        if pt.packet_type != Some(packet_type::DATA) {
            continue;
        }
        let payload_id = pt.payload_header.as_ref().and_then(|h| h.id).unwrap_or(-1);
        let Some(chunk) = pt.payload_chunk else {
            continue;
        };
        let is_last = (chunk.flags.unwrap_or(0) & chunk_flags::LAST_CHUNK) != 0;
        let data = chunk.body.unwrap_or_default();

        if let Some((path, file)) = open_files.get_mut(&payload_id) {
            if !data.is_empty() {
                file.write_all(&data).await?;
            }
            if is_last {
                file.flush().await?;
                saved_paths.push(path.clone());
            }
        }
    }

    let _ = event_tx
        .send(TransferEvent::IncomingCompleted {
            sender_name,
            saved_paths,
        })
        .await;
    Ok(())
}

/// Sends one or more local files to a discovered Quick Share peer.
pub async fn send_files(
    config: &QuickShareConfig,
    target: &DiscoveredDevice,
    paths: &[PathBuf],
    event_tx: Option<mpsc::Sender<TransferEvent>>,
) -> Result<()> {
    let mut candidate_addrs: Vec<std::net::IpAddr> = target
        .addresses
        .iter()
        .copied()
        .filter(|ip| ip.is_ipv4())
        .collect();
    candidate_addrs.extend(target.addresses.iter().copied().filter(|ip| {
        if let std::net::IpAddr::V6(v6) = ip {
            // Unscoped link-local IPv6 (fe80::/10) cannot be connected without a scope_id.
            !(v6.segments()[0] & 0xffc0 == 0xfe80)
        } else {
            false
        }
    }));

    if candidate_addrs.is_empty() {
        bail!(
            "target device {} has no routable IPv4 or global IPv6 address (found: {:?})",
            target.device_name,
            target.addresses
        );
    }

    let mut stream = None;
    let mut last_err = None;
    for addr in &candidate_addrs {
        match TcpStream::connect((*addr, target.port)).await {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }
    let stream = stream.with_context(|| {
        format!(
            "failed to connect to {} ({:?}:{}): {:?}",
            target.device_name, candidate_addrs, target.port, last_err
        )
    })?;

    send_files_over_stream(config, &target.device_name, stream, paths, event_tx).await
}

/// Sends one or more local files over an already-connected transport stream
/// (TCP, Bluetooth RFCOMM, BLE L2CAP, or Wi-Fi Direct socket).
pub async fn send_files_over_stream<S>(
    config: &QuickShareConfig,
    peer_name: &str,
    mut stream: S,
    paths: &[PathBuf],
    event_tx: Option<mpsc::Sender<TransferEvent>>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{

    // 1. Nearby Connections ConnectionRequest
    let ep_info = encode_endpoint_info_bytes(&config.device_name, config.device_type);
    write_offline_frame(
        &mut stream,
        &OfflineFrame {
            version: Some(1),
            v1: Some(V1Frame {
                r#type: Some(frame_type::CONNECTION_REQUEST),
                connection_request: Some(ConnectionRequestFrame {
                    endpoint_id: Some(config.endpoint_id.clone()),
                    endpoint_name: Some(ep_info.clone()),
                    handshake_data: None,
                    nonce: Some(1),
                    mediums: vec![5], // WIFI_LAN
                    endpoint_info: Some(ep_info),
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    // 2. UKEY2 handshake
    let keys = perform_ukey2_handshake(&mut stream, true).await?;

    // 3. Nearby Connections ConnectionResponse (exchange plaintext ConnectionResponse before D2D encryption)
    loop {
        let resp = read_offline_frame(&mut stream).await?;
        let Some(v1) = resp.v1 else { continue };
        match v1.r#type {
            Some(frame_type::CONNECTION_RESPONSE) => {
                let accepted_conn = v1
                    .connection_response
                    .and_then(|c| c.status)
                    .unwrap_or(-1)
                    == 0;
                if !accepted_conn {
                    bail!("peer rejected Nearby ConnectionRequest");
                }
                break;
            }
            Some(frame_type::DISCONNECTION) => bail!("peer sent DISCONNECTION during handshake"),
            _ => continue,
        }
    }
    write_offline_frame(
        &mut stream,
        &OfflineFrame {
            version: Some(1),
            v1: Some(V1Frame {
                r#type: Some(frame_type::CONNECTION_RESPONSE),
                connection_response: Some(ConnectionResponseFrame {
                    status: Some(0),
                    handshake_data: None,
                    response: Some(1), // ACCEPT
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    // 4. PairedKeyEncryption & PairedKeyResult exchange
    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        1,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::PAIRED_KEY_ENCRYPTION),
                paired_key_encryption: Some(PairedKeyEncryptionFrame {
                    signed_data: Some(vec![0u8; 72]),
                    secret_id_hash: Some(vec![0u8; 6]),
                    optional_signed_data: None,
                }),
                ..Default::default()
            }),
        },
    )
    .await?;
    let _ = read_encrypted_sharing_frame(&mut stream, &keys).await?;

    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        2,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::PAIRED_KEY_RESULT),
                paired_key_result: Some(PairedKeyResultFrame { status: Some(4) }),
                ..Default::default()
            }),
        },
    )
    .await?;
    let _ = read_encrypted_sharing_frame(&mut stream, &keys).await?;

    // 5. Sharing IntroductionFrame
    let mut metadata_list = Vec::with_capacity(paths.len());
    let mut offers = Vec::with_capacity(paths.len());
    for (idx, path) in paths.iter().enumerate() {
        let meta = fs::metadata(path).await?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("file_{idx}"));
        let payload_id = (idx as i64) + 100;
        let (mime, file_type) = detect_mime_and_file_type(path);
        metadata_list.push(FileMetadata {
            name: Some(name.clone()),
            r#type: Some(file_type),
            payload_id: Some(payload_id),
            size: Some(meta.len() as i64),
            mime_type: Some(mime.to_string()),
            id: Some(payload_id),
            parent_folder: None,
        });
        offers.push(FileOffer {
            file_id: payload_id,
            name,
            size: meta.len(),
            mime_type: mime.to_string(),
        });
    }

    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        3,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::INTRODUCTION),
                introduction: Some(IntroductionFrame {
                    file_metadata: metadata_list,
                    text_metadata: Vec::new(),
                    start_transfer: Some(true),
                    wifi_credentials_metadata: Vec::new(),
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    let consent = read_encrypted_sharing_frame(&mut stream, &keys).await?;
    let consent_status = consent
        .v1
        .and_then(|v| v.connection_response)
        .and_then(|c| c.status)
        .unwrap_or(sharing_response_status::REJECT);
    if consent_status != sharing_response_status::ACCEPT {
        bail!("{peer_name} declined the transfer");
    }

    // 6. Send encrypted file chunks (data chunks with flags=0, then trailing LAST_CHUNK marker)
    for (idx, path) in paths.iter().enumerate() {
        let offer = &offers[idx];
        let mut file = File::open(path).await?;
        let mut buf = vec![0u8; CHUNK_SIZE];
        let mut offset = 0u64;

        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            send_encrypted_file_chunk(&mut stream, &keys, offer, offset, &buf[..n], false).await?;
            offset += n as u64;

            if let Some(tx) = &event_tx {
                let _ = tx
                    .send(TransferEvent::OutgoingProgress {
                        file_name: offer.name.clone(),
                        bytes_sent: offset,
                        total_bytes: offer.size,
                    })
                    .await;
            }
        }
        // Trailing empty LAST_CHUNK marker required by Android Nearby Connections
        send_encrypted_file_chunk(&mut stream, &keys, offer, offset, &[], true).await?;
    }

    stream.flush().await?;
    // Keep the TCP socket open while Android finishes reading/writing all chunks and
    // sends DISCONNECTION (closing immediately with unread KEEP_ALIVE triggers TCP RST).
    let drain_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while tokio::time::Instant::now() < drain_deadline {
        match tokio::time::timeout(
            std::time::Duration::from_millis(500),
            read_encrypted_offline_frame(&mut stream, &keys),
        )
        .await
        {
            Ok(Ok(frame)) => {
                let Some(v1) = frame.v1 else { continue };
                match v1.r#type {
                    Some(frame_type::DISCONNECTION) => break,
                    Some(frame_type::KEEP_ALIVE) => {
                        let seq = v1.keep_alive.and_then(|k| k.seq_num);
                        let ack = OfflineFrame {
                            version: Some(1),
                            v1: Some(V1Frame {
                                r#type: Some(frame_type::KEEP_ALIVE),
                                keep_alive: Some(crate::proto::KeepAliveFrame {
                                    ack: Some(true),
                                    seq_num: seq,
                                }),
                                ..Default::default()
                            }),
                        };
                        let _ = write_encrypted_offline_frame(&mut stream, &keys, &ack).await;
                    }
                    _ => {}
                }
            }
            Ok(Err(_)) => break,
            Err(_) => continue,
        }
    }
    let _ = stream.shutdown().await;

    if let Some(tx) = &event_tx {
        let _ = tx
            .send(TransferEvent::OutgoingCompleted {
                target_name: peer_name.to_string(),
                file_count: paths.len(),
            })
            .await;
    }

    Ok(())
}

/// Sends a text snippet or URL (`IntroductionFrame.text_metadata`) to a Quick Share peer.
pub async fn send_text(
    config: &QuickShareConfig,
    target: &DiscoveredDevice,
    text: &str,
) -> Result<()> {
    let ip = target
        .addresses
        .iter()
        .copied()
        .find(|ip| ip.is_ipv4())
        .context("target device has no IPv4 address")?;
    let mut stream = TcpStream::connect((ip, target.port)).await?;

    let ep_info = encode_endpoint_info_bytes(&config.device_name, config.device_type);
    write_offline_frame(
        &mut stream,
        &OfflineFrame {
            version: Some(1),
            v1: Some(V1Frame {
                r#type: Some(frame_type::CONNECTION_REQUEST),
                connection_request: Some(ConnectionRequestFrame {
                    endpoint_id: Some(config.endpoint_id.clone()),
                    endpoint_name: Some(ep_info.clone()),
                    handshake_data: None,
                    nonce: Some(1),
                    mediums: vec![5],
                    endpoint_info: Some(ep_info),
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    let keys = perform_ukey2_handshake(&mut stream, true).await?;
    loop {
        let resp = read_offline_frame(&mut stream).await?;
        if resp.v1.and_then(|v| v.r#type) == Some(frame_type::CONNECTION_RESPONSE) {
            break;
        }
    }
    write_offline_frame(
        &mut stream,
        &OfflineFrame {
            version: Some(1),
            v1: Some(V1Frame {
                r#type: Some(frame_type::CONNECTION_RESPONSE),
                connection_response: Some(ConnectionResponseFrame {
                    status: Some(0),
                    handshake_data: None,
                    response: Some(1),
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        1,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::PAIRED_KEY_ENCRYPTION),
                paired_key_encryption: Some(PairedKeyEncryptionFrame {
                    signed_data: Some(vec![0u8; 72]),
                    secret_id_hash: Some(vec![0u8; 6]),
                    optional_signed_data: None,
                }),
                ..Default::default()
            }),
        },
    )
    .await?;
    let _ = read_encrypted_sharing_frame(&mut stream, &keys).await?;
    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        2,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::PAIRED_KEY_RESULT),
                paired_key_result: Some(PairedKeyResultFrame { status: Some(4) }),
                ..Default::default()
            }),
        },
    )
    .await?;
    let _ = read_encrypted_sharing_frame(&mut stream, &keys).await?;

    let payload_id = 1000i64;
    let text_bytes = text.as_bytes();
    let title: String = text.chars().take(32).collect();
    let text_type = if text.starts_with("http://") || text.starts_with("https://") {
        2
    } else {
        1
    };
    write_encrypted_sharing_frame(
        &mut stream,
        &keys,
        3,
        &SharingFrame {
            version: Some(1),
            v1: Some(SharingV1Frame {
                r#type: Some(sharing_frame_type::INTRODUCTION),
                introduction: Some(IntroductionFrame {
                    file_metadata: Vec::new(),
                    text_metadata: vec![crate::proto::TextMetadata {
                        text_title: Some(title.clone()),
                        r#type: Some(text_type),
                        payload_id: Some(payload_id),
                        size: Some(text_bytes.len() as i64),
                    }],
                    start_transfer: Some(true),
                    wifi_credentials_metadata: Vec::new(),
                }),
                ..Default::default()
            }),
        },
    )
    .await?;

    let consent = read_encrypted_sharing_frame(&mut stream, &keys).await?;
    let status = consent
        .v1
        .and_then(|v| v.connection_response)
        .and_then(|c| c.status)
        .unwrap_or(sharing_response_status::REJECT);
    if status != sharing_response_status::ACCEPT {
        bail!("{} declined the text share", target.device_name);
    }

    let offer = FileOffer {
        file_id: payload_id,
        name: title,
        size: text_bytes.len() as u64,
        mime_type: "text/plain".to_string(),
    };
    send_encrypted_file_chunk(&mut stream, &keys, &offer, 0, text_bytes, false).await?;
    send_encrypted_file_chunk(&mut stream, &keys, &offer, text_bytes.len() as u64, &[], true).await?;
    stream.flush().await?;
    let _ = stream.shutdown().await;
    Ok(())
}

async fn send_encrypted_file_chunk<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    keys: &crate::protocol::SessionKeys,
    offer: &FileOffer,
    offset: u64,
    plaintext: &[u8],
    is_last: bool,
) -> Result<()> {
    let flags = if is_last { chunk_flags::LAST_CHUNK } else { 0 };
    let frame = OfflineFrame {
        version: Some(1),
        v1: Some(V1Frame {
            r#type: Some(frame_type::PAYLOAD_TRANSFER),
            payload_transfer: Some(PayloadTransferFrame {
                packet_type: Some(packet_type::DATA),
                payload_header: Some(PayloadHeader {
                    id: Some(offer.file_id),
                    r#type: Some(payload_type::FILE),
                    total_size: Some(offer.size as i64),
                    is_sensitive: Some(false),
                    file_name: Some(offer.name.clone()),
                    parent_folder: None,
                }),
                payload_chunk: Some(PayloadChunk {
                    flags: Some(flags),
                    offset: Some(offset as i64),
                    body: Some(plaintext.to_vec()),
                }),
                control_message: None,
            }),
            ..Default::default()
        }),
    };
    write_encrypted_offline_frame(stream, keys, &frame).await
}

/// Maps common file extensions to `(mime_type, sharing.nearby.FileMetadata.Type)`
/// so Android/Pixel renders photo, video, audio, and document previews properly.
pub fn detect_mime_and_file_type(path: &Path) -> (&'static str, i32) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => ("image/png", 1),
        "jpg" | "jpeg" => ("image/jpeg", 1),
        "webp" => ("image/webp", 1),
        "gif" => ("image/gif", 1),
        "heic" | "heif" => ("image/heic", 1),
        "mp4" | "m4v" => ("video/mp4", 2),
        "mov" => ("video/quicktime", 2),
        "mkv" => ("video/x-matroska", 2),
        "webm" => ("video/webm", 2),
        "mp3" => ("audio/mpeg", 4),
        "wav" => ("audio/wav", 4),
        "m4a" => ("audio/mp4", 4),
        "ogg" => ("audio/ogg", 4),
        "flac" => ("audio/flac", 4),
        "pdf" => ("application/pdf", 0),
        "txt" | "log" | "md" => ("text/plain", 0),
        "json" => ("application/json", 0),
        "zip" => ("application/zip", 0),
        "apk" => ("application/vnd.android.package-archive", 3),
        _ => ("application/octet-stream", 0),
    }
}

fn sanitize_filename(name: &str) -> String {
    Path::new(name)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty() && s != "." && s != "..")
        .unwrap_or_else(|| "received_file".to_string())
}

fn sanitize_relative_dir(rel: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in Path::new(rel).components() {
        if let std::path::Component::Normal(s) = comp {
            out.push(s);
        }
    }
    out
}

fn unique_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(filename);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str());
    for i in 1..10_000 {
        let numbered = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let p = dir.join(numbered);
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{}_{}", uuid::Uuid::new_v4(), filename))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeviceType;
    use std::net::{IpAddr, Ipv4Addr};

    #[tokio::test]
    async fn end_to_end_loopback_file_transfer() {
        let temp_dir = std::env::temp_dir().join(format!("qs_test_{}", uuid::Uuid::new_v4()));
        let recv_dir = temp_dir.join("recv");
        fs::create_dir_all(&temp_dir).await.unwrap();

        let src_file = temp_dir.join("hello.txt");
        fs::write(&src_file, b"QuickShare protobuf + UKEY2 test payload")
            .await
            .unwrap();

        let mut recv_cfg = QuickShareConfig::default();
        recv_cfg.device_name = "ReceiverPC".into();
        recv_cfg.endpoint_id = "RCV1".into();
        recv_cfg.download_dir = recv_dir.clone();
        recv_cfg.listen_port = 0;

        let (prompt_tx, mut prompt_rx) = mpsc::channel(4);
        let (event_tx, mut event_rx) = mpsc::channel(8);
        let port = start_receiver(recv_cfg, prompt_tx, event_tx).await.unwrap();

        // Auto-accept prompt in background
        tokio::spawn(async move {
            if let Some(prompt) = prompt_rx.recv().await {
                assert_eq!(prompt.sender_name, "SenderPC");
                assert_eq!(prompt.files.len(), 1);
                let _ = prompt.decision_tx.send(true);
            }
        });

        let mut send_cfg = QuickShareConfig::default();
        send_cfg.device_name = "SenderPC".into();
        send_cfg.endpoint_id = "SND1".into();

        let target = DiscoveredDevice {
            endpoint_id: "RCV1".into(),
            device_name: "ReceiverPC".into(),
            device_type: DeviceType::Laptop,
            addresses: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            port,
            fullname: "RCV1._FC9F5ED42C8A._tcp.local.".into(),
        };

        send_files(&send_cfg, &target, &[src_file], None).await.unwrap();

        let ev = event_rx.recv().await.unwrap();
        match ev {
            TransferEvent::IncomingCompleted { saved_paths, .. } => {
                assert_eq!(saved_paths.len(), 1);
                let content = fs::read(&saved_paths[0]).await.unwrap();
                assert_eq!(content, b"QuickShare protobuf + UKEY2 test payload");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        let _ = fs::remove_dir_all(&temp_dir).await;
    }

    #[tokio::test]
    async fn end_to_end_loopback_text_transfer() {
        let temp_dir = std::env::temp_dir().join(format!("qs_text_{}", uuid::Uuid::new_v4()));
        let recv_dir = temp_dir.join("recv");
        fs::create_dir_all(&recv_dir).await.unwrap();

        let recv_cfg = QuickShareConfig {
            endpoint_id: "TXT1".to_string(),
            device_name: "Ubuntu-Text-Recv".to_string(),
            download_dir: recv_dir.clone(),
            ..Default::default()
        };
        let send_cfg = QuickShareConfig {
            endpoint_id: "TXT2".to_string(),
            device_name: "Ubuntu-Text-Send".to_string(),
            ..Default::default()
        };

        let (prompt_tx, mut prompt_rx) = mpsc::channel(4);
        let (event_tx, mut event_rx) = mpsc::channel(8);
        let port = start_receiver(recv_cfg, prompt_tx, event_tx).await.unwrap();

        tokio::spawn(async move {
            if let Some(prompt) = prompt_rx.recv().await {
                let _ = prompt.decision_tx.send(true);
            }
        });

        let target = DiscoveredDevice {
            endpoint_id: "TXT1".to_string(),
            device_name: "Ubuntu-Text-Recv".to_string(),
            device_type: crate::config::DeviceType::Laptop,
            addresses: vec![std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
            port,
            fullname: "text._FC9F5ED42C8A._tcp.local.".to_string(),
        };
        send_text(&send_cfg, &target, "https://example.com/quickshare")
            .await
            .unwrap();

        let ev = event_rx.recv().await.unwrap();
        match ev {
            TransferEvent::IncomingCompleted { saved_paths, .. } => {
                assert_eq!(saved_paths.len(), 1);
                let content = fs::read_to_string(&saved_paths[0]).await.unwrap();
                assert_eq!(content, "https://example.com/quickshare");
            }
            other => panic!("unexpected event: {other:?}"),
        }
        let _ = fs::remove_dir_all(&temp_dir).await;
    }

    #[test]
    fn mime_and_file_type_detection() {
        assert_eq!(
            detect_mime_and_file_type(Path::new("photo.PNG")),
            ("image/png", 1)
        );
        assert_eq!(
            detect_mime_and_file_type(Path::new("clip.mp4")),
            ("video/mp4", 2)
        );
        assert_eq!(
            detect_mime_and_file_type(Path::new("doc.pdf")),
            ("application/pdf", 0)
        );
        assert_eq!(
            detect_mime_and_file_type(Path::new("song.mp3")),
            ("audio/mpeg", 4)
        );
        assert_eq!(
            detect_mime_and_file_type(Path::new("app.apk")),
            ("application/vnd.android.package-archive", 3)
        );
        assert_eq!(
            detect_mime_and_file_type(Path::new("data.bin")),
            ("application/octet-stream", 0)
        );
    }
}
