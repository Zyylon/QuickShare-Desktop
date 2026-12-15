use crate::config::QuickShareConfig;
use crate::discovery::DiscoveredDevice;
use crate::protocol::FileOffer;
use crate::transfer::{IncomingTransferPrompt, TransferEvent};
use anyhow::{Context, Result, bail};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::fs::{self, File};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tracing::{info, warn};

/// AirDrop DNS-SD service type observed in `com.google.android.mosey` (`_airdrop._tcp`).
pub const AIRDROP_SERVICE_TYPE: &str = "_airdrop._tcp.local.";
/// Standard AirDrop capability flags TXT value (`flags`).
pub const AIRDROP_CAPABILITY_FLAGS: &str = "1019";

/// Splits an Android Motion Photo (`GCamera:MotionPhoto="1"` JPEG + appended MP4)
/// into `(still_jpeg, motion_mp4)` for AirDrop / Live Photo interoperability.
pub fn extract_motion_photo_parts(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let has_xmp = bytes
        .windows(b"MotionPhoto".len())
        .any(|w| w == b"MotionPhoto");
    if !has_xmp {
        return None;
    }
    for pos in 8..bytes.len().saturating_sub(8) {
        if bytes[pos + 4..pos + 8] == *b"ftyp" && bytes[pos..pos + 3] == [0x00, 0x00, 0x00] {
            return Some((&bytes[..pos], &bytes[pos..]));
        }
    }
    None
}

/// Ensures a self-signed ECDSA P-256 TLS identity (`airdrop_cert.pem` + `airdrop_key.pem`)
/// exists for AirDrop HTTPS/TLS (`mosey::SslContextProvider`).
pub async fn ensure_airdrop_tls_identity(cert_dir: &Path) -> Result<(PathBuf, PathBuf)> {
    fs::create_dir_all(cert_dir).await?;
    let cert_path = cert_dir.join("airdrop_cert.pem");
    let key_path = cert_dir.join("airdrop_key.pem");
    if cert_path.exists() && key_path.exists() {
        return Ok((cert_path, key_path));
    }
    let status = tokio::process::Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-keyout",
        ])
        .arg(&key_path)
        .arg("-out")
        .arg(&cert_path)
        .args(["-days", "365", "-nodes", "-subj", "/CN=QuickShareAirDrop"])
        .status()
        .await
        .context("failed to run openssl to generate AirDrop TLS cert")?;
    if !status.success() {
        bail!("openssl cert generation exited with {status}");
    }
    Ok((cert_path, key_path))
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlistValue {
    Bool(bool),
    Int(i64),
    Data(Vec<u8>),
    String(String),
    Array(Vec<PlistValue>),
    Dict(BTreeMap<String, PlistValue>),
}

/// Encodes a `PlistValue` (typically `PlistValue::Dict`) into Apple `bplist00` binary format.
pub fn encode_bplist(root: &PlistValue) -> Vec<u8> {
    // Build flat object table with child indices
    enum FlatObj {
        Bool(bool),
        Int(i64),
        Data(Vec<u8>),
        String(String),
        Array(Vec<usize>),
        Dict(Vec<(usize, usize)>),
    }

    let mut flat: Vec<FlatObj> = Vec::new();
    fn flatten(val: &PlistValue, flat: &mut Vec<FlatObj>) -> usize {
        let idx = flat.len();
        match val {
            PlistValue::Bool(b) => {
                flat.push(FlatObj::Bool(*b));
            }
            PlistValue::Int(i) => {
                flat.push(FlatObj::Int(*i));
            }
            PlistValue::Data(d) => {
                flat.push(FlatObj::Data(d.clone()));
            }
            PlistValue::String(s) => {
                flat.push(FlatObj::String(s.clone()));
            }
            PlistValue::Array(items) => {
                flat.push(FlatObj::Array(Vec::new()));
                let mut child_idxs = Vec::with_capacity(items.len());
                for item in items {
                    child_idxs.push(flatten(item, flat));
                }
                flat[idx] = FlatObj::Array(child_idxs);
            }
            PlistValue::Dict(map) => {
                flat.push(FlatObj::Dict(Vec::new()));
                let mut pairs = Vec::with_capacity(map.len());
                let mut keys = Vec::with_capacity(map.len());
                for k in map.keys() {
                    keys.push(flatten(&PlistValue::String(k.clone()), flat));
                }
                for (ki, v) in keys.into_iter().zip(map.values()) {
                    let vi = flatten(v, flat);
                    pairs.push((ki, vi));
                }
                flat[idx] = FlatObj::Dict(pairs);
            }
        }
        idx
    }

    flatten(root, &mut flat);

    let obj_ref_size: u8 = if flat.len() < 256 { 1 } else { 2 };
    let mut buf = Vec::from(&b"bplist00"[..]);
    let mut offsets = Vec::with_capacity(flat.len());

    fn write_len_header(buf: &mut Vec<u8>, marker_hi: u8, len: usize) {
        if len < 15 {
            buf.push(marker_hi | (len as u8));
        } else {
            buf.push(marker_hi | 0x0F);
            if len <= u8::MAX as usize {
                buf.push(0x10);
                buf.push(len as u8);
            } else if len <= u16::MAX as usize {
                buf.push(0x11);
                buf.extend_from_slice(&(len as u16).to_be_bytes());
            } else {
                buf.push(0x12);
                buf.extend_from_slice(&(len as u32).to_be_bytes());
            }
        }
    }

    fn write_ref(buf: &mut Vec<u8>, idx: usize, ref_size: u8) {
        if ref_size == 1 {
            buf.push(idx as u8);
        } else {
            buf.extend_from_slice(&(idx as u16).to_be_bytes());
        }
    }

    for obj in &flat {
        offsets.push(buf.len() as u64);
        match obj {
            FlatObj::Bool(false) => buf.push(0x08),
            FlatObj::Bool(true) => buf.push(0x09),
            FlatObj::Int(v) => {
                buf.push(0x13);
                buf.extend_from_slice(&v.to_be_bytes());
            }
            FlatObj::Data(d) => {
                write_len_header(&mut buf, 0x40, d.len());
                buf.extend_from_slice(d);
            }
            FlatObj::String(s) => {
                if s.is_ascii() {
                    write_len_header(&mut buf, 0x50, s.len());
                    buf.extend_from_slice(s.as_bytes());
                } else {
                    let utf16: Vec<u16> = s.encode_utf16().collect();
                    write_len_header(&mut buf, 0x60, utf16.len());
                    for u in utf16 {
                        buf.extend_from_slice(&u.to_be_bytes());
                    }
                }
            }
            FlatObj::Array(items) => {
                write_len_header(&mut buf, 0xA0, items.len());
                for &child in items {
                    write_ref(&mut buf, child, obj_ref_size);
                }
            }
            FlatObj::Dict(pairs) => {
                write_len_header(&mut buf, 0xD0, pairs.len());
                for &(k, _) in pairs {
                    write_ref(&mut buf, k, obj_ref_size);
                }
                for &(_, v) in pairs {
                    write_ref(&mut buf, v, obj_ref_size);
                }
            }
        }
    }

    let offset_table_offset = buf.len() as u64;
    let offset_int_size: u8 = if offset_table_offset <= u8::MAX as u64 {
        1
    } else if offset_table_offset <= u16::MAX as u64 {
        2
    } else {
        4
    };
    for off in &offsets {
        match offset_int_size {
            1 => buf.push(*off as u8),
            2 => buf.extend_from_slice(&(*off as u16).to_be_bytes()),
            _ => buf.extend_from_slice(&(*off as u32).to_be_bytes()),
        }
    }

    // 32-byte bplist trailer
    buf.extend_from_slice(&[0u8; 6]);
    buf.push(offset_int_size);
    buf.push(obj_ref_size);
    buf.extend_from_slice(&(flat.len() as u64).to_be_bytes());
    buf.extend_from_slice(&0u64.to_be_bytes()); // top object index 0
    buf.extend_from_slice(&offset_table_offset.to_be_bytes());
    buf
}

/// Decodes an Apple `bplist00` binary plist payload.
pub fn decode_bplist(bytes: &[u8]) -> Result<PlistValue> {
    if bytes.len() < 40 || !bytes.starts_with(b"bplist00") {
        bail!("not a valid bplist00 payload");
    }
    let trailer = &bytes[bytes.len() - 32..];
    let offset_int_size = trailer[6] as usize;
    let obj_ref_size = trailer[7] as usize;
    let num_objects = u64::from_be_bytes(trailer[8..16].try_into()?) as usize;
    let top_object = u64::from_be_bytes(trailer[16..24].try_into()?) as usize;
    let offset_table_offset = u64::from_be_bytes(trailer[24..32].try_into()?) as usize;

    if offset_table_offset + num_objects * offset_int_size > bytes.len() - 32 {
        bail!("bplist offset table out of bounds");
    }

    let mut offsets = Vec::with_capacity(num_objects);
    for i in 0..num_objects {
        let start = offset_table_offset + i * offset_int_size;
        let mut val = 0usize;
        for &b in &bytes[start..start + offset_int_size] {
            val = (val << 8) | (b as usize);
        }
        offsets.push(val);
    }

    fn read_int(bytes: &[u8], pos: usize, size_pow: u8) -> Result<(usize, usize)> {
        let byte_len = 1usize << (size_pow as usize);
        if pos + byte_len > bytes.len() {
            bail!("bplist int out of bounds");
        }
        let mut v = 0usize;
        for &b in &bytes[pos..pos + byte_len] {
            v = (v << 8) | (b as usize);
        }
        Ok((v, pos + byte_len))
    }

    fn read_len(bytes: &[u8], pos: usize, info: u8) -> Result<(usize, usize)> {
        if info < 0x0F {
            Ok((info as usize, pos))
        } else {
            let marker = *bytes.get(pos).context("bplist len marker EOF")?;
            if (marker & 0xF0) != 0x10 {
                bail!("unexpected bplist length marker");
            }
            read_int(bytes, pos + 1, marker & 0x0F)
        }
    }

    fn read_ref(bytes: &[u8], pos: usize, ref_size: usize) -> Result<usize> {
        if pos + ref_size > bytes.len() {
            bail!("bplist ref out of bounds");
        }
        let mut v = 0usize;
        for &b in &bytes[pos..pos + ref_size] {
            v = (v << 8) | (b as usize);
        }
        Ok(v)
    }

    fn parse_obj(
        bytes: &[u8],
        offsets: &[usize],
        ref_size: usize,
        idx: usize,
        depth: usize,
    ) -> Result<PlistValue> {
        if depth > 32 {
            bail!("bplist recursion limit exceeded");
        }
        let off = *offsets.get(idx).context("bplist object index out of range")?;
        let marker = *bytes.get(off).context("bplist object offset EOF")?;
        let kind = marker & 0xF0;
        let info = marker & 0x0F;
        let pos = off + 1;

        match marker {
            0x08 => Ok(PlistValue::Bool(false)),
            0x09 => Ok(PlistValue::Bool(true)),
            _ => match kind {
                0x10 => {
                    let byte_len = 1usize << (info as usize);
                    if pos + byte_len > bytes.len() {
                        bail!("bplist int EOF");
                    }
                    let mut v = 0i64;
                    for &b in &bytes[pos..pos + byte_len] {
                        v = (v << 8) | (b as i64);
                    }
                    Ok(PlistValue::Int(v))
                }
                0x40 => {
                    let (len, p) = read_len(bytes, pos, info)?;
                    let end = p + len;
                    if end > bytes.len() {
                        bail!("bplist data EOF");
                    }
                    Ok(PlistValue::Data(bytes[p..end].to_vec()))
                }
                0x50 => {
                    let (len, p) = read_len(bytes, pos, info)?;
                    let end = p + len;
                    if end > bytes.len() {
                        bail!("bplist ascii string EOF");
                    }
                    Ok(PlistValue::String(
                        String::from_utf8_lossy(&bytes[p..end]).to_string(),
                    ))
                }
                0x60 => {
                    let (len, p) = read_len(bytes, pos, info)?;
                    let end = p + len * 2;
                    if end > bytes.len() {
                        bail!("bplist utf16 string EOF");
                    }
                    let units: Vec<u16> = bytes[p..end]
                        .chunks_exact(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect();
                    Ok(PlistValue::String(String::from_utf16_lossy(&units)))
                }
                0xA0 => {
                    let (count, p) = read_len(bytes, pos, info)?;
                    let mut out = Vec::with_capacity(count);
                    for i in 0..count {
                        let r = read_ref(bytes, p + i * ref_size, ref_size)?;
                        out.push(parse_obj(bytes, offsets, ref_size, r, depth + 1)?);
                    }
                    Ok(PlistValue::Array(out))
                }
                0xD0 => {
                    let (count, p) = read_len(bytes, pos, info)?;
                    let mut dict = BTreeMap::new();
                    for i in 0..count {
                        let kr = read_ref(bytes, p + i * ref_size, ref_size)?;
                        let vr = read_ref(bytes, p + (count + i) * ref_size, ref_size)?;
                        let PlistValue::String(key) =
                            parse_obj(bytes, offsets, ref_size, kr, depth + 1)?
                        else {
                            continue;
                        };
                        let val = parse_obj(bytes, offsets, ref_size, vr, depth + 1)?;
                        dict.insert(key, val);
                    }
                    Ok(PlistValue::Dict(dict))
                }
                _ => bail!("unsupported bplist marker 0x{marker:02x}"),
            },
        }
    }

    parse_obj(bytes, &offsets, obj_ref_size, top_object, 0)
}

/// Encodes files into portable ASCII CPIO (`070707`) format for AirDrop `/Upload`.
pub fn encode_cpio_odc(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (idx, (name, data)) in entries.iter().enumerate() {
        let name_bytes = name.as_bytes();
        let namesize = name_bytes.len() + 1;
        let hdr = format!(
            "070707{:06o}{:06o}{:06o}{:06o}{:06o}{:06o}{:06o}{:011o}{:06o}{:011o}",
            0,
            idx + 1,
            0o100644,
            0,
            0,
            1,
            0,
            0,
            namesize,
            data.len()
        );
        out.extend_from_slice(hdr.as_bytes());
        out.extend_from_slice(name_bytes);
        out.push(0);
        out.extend_from_slice(data);
    }
    let trailer_name = b"TRAILER!!!\0";
    let trailer_hdr = format!(
        "070707{:06o}{:06o}{:06o}{:06o}{:06o}{:06o}{:06o}{:011o}{:06o}{:011o}",
        0,
        0,
        0,
        0,
        0,
        1,
        0,
        0,
        trailer_name.len(),
        0
    );
    out.extend_from_slice(trailer_hdr.as_bytes());
    out.extend_from_slice(trailer_name);
    out
}

/// Decodes a portable ASCII CPIO (`070707`) archive into `(filename, bytes)` pairs.
pub fn decode_cpio_odc(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut pos = 0usize;
    let mut files = Vec::new();
    while pos + 76 <= bytes.len() {
        let hdr = std::str::from_utf8(&bytes[pos..pos + 76]).context("invalid CPIO header")?;
        if !hdr.starts_with("070707") {
            bail!("unsupported CPIO magic");
        }
        let mode = u32::from_str_radix(&hdr[18..24], 8).unwrap_or(0);
        let namesize = usize::from_str_radix(&hdr[59..65], 8).context("invalid CPIO namesize")?;
        let filesize = usize::from_str_radix(&hdr[65..76], 8).context("invalid CPIO filesize")?;
        pos += 76;
        if pos + namesize + filesize > bytes.len() {
            bail!("truncated CPIO entry");
        }
        let raw_name = &bytes[pos..pos + namesize];
        let name = String::from_utf8_lossy(raw_name)
            .trim_end_matches('\0')
            .to_string();
        pos += namesize;
        let data = bytes[pos..pos + filesize].to_vec();
        pos += filesize;
        if name == "TRAILER!!!" {
            break;
        }
        if (mode & 0o170000) == 0o100000 || filesize > 0 {
            let clean = Path::new(&name)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "airdrop_file".to_string());
            files.push((clean, data));
        }
    }
    Ok(files)
}

/// Starts an AirDrop/Mosey HTTP/1.1 + HTTPS/TLS (`AirDrop/1.0`) receiver for `/Discover`, `/Ask`, and `/Upload`.
pub async fn start_airdrop_receiver(
    config: QuickShareConfig,
    prompt_tx: mpsc::Sender<IncomingTransferPrompt>,
    event_tx: mpsc::Sender<TransferEvent>,
) -> Result<u16> {
    let tls_acceptor = if let Some(cfg_dir) = QuickShareConfig::config_path().parent() {
        ensure_airdrop_tls_identity(cfg_dir)
            .await
            .ok()
            .and_then(|(c, k)| build_tls_acceptor_from_pem(&c, &k).ok())
    } else {
        None
    };

    let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
    let port = listener.local_addr()?.port();
    info!(port, tls = tls_acceptor.is_some(), "AirDrop (_airdrop._tcp) receiver listening");

    tokio::spawn(async move {
        while let Ok((stream, addr)) = listener.accept().await {
            let cfg = config.clone();
            let ptx = prompt_tx.clone();
            let etx = event_tx.clone();
            let acc = tls_acceptor.clone();
            tokio::spawn(async move {
                let mut first = [0u8; 1];
                let is_tls = stream.peek(&mut first).await.is_ok_and(|n| n == 1 && first[0] == 0x16);
                let res = if is_tls && let Some(acceptor) = acc {
                    match acceptor.accept(stream).await {
                        Ok(tls_stream) => handle_airdrop_connection(tls_stream, cfg, ptx, etx).await,
                        Err(err) => Err(err.into()),
                    }
                } else {
                    handle_airdrop_connection(stream, cfg, ptx, etx).await
                };
                if let Err(err) = res {
                    warn!(?err, %addr, "AirDrop session error");
                }
            });
        }
    });

    Ok(port)
}

fn parse_pem_section(pem: &str, begin: &str, end: &str) -> Result<Vec<u8>> {
    use base64::Engine;
    let start = pem.find(begin).context("missing PEM header")? + begin.len();
    let stop = pem[start..].find(end).context("missing PEM footer")? + start;
    let b64: String = pem[start..stop].chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("invalid base64 in PEM")
}

fn build_tls_acceptor_from_pem(cert_path: &Path, key_path: &Path) -> Result<TlsAcceptor> {
    let cert_pem = std::fs::read_to_string(cert_path)?;
    let key_pem = std::fs::read_to_string(key_path)?;
    let cert_der = CertificateDer::from(parse_pem_section(
        &cert_pem,
        "-----BEGIN CERTIFICATE-----",
        "-----END CERTIFICATE-----",
    )?);
    let key_der = if key_pem.contains("BEGIN PRIVATE KEY") {
        PrivateKeyDer::try_from(parse_pem_section(
            &key_pem,
            "-----BEGIN PRIVATE KEY-----",
            "-----END PRIVATE KEY-----",
        )?)
        .map_err(|e| anyhow::anyhow!("{e}"))?
    } else {
        PrivateKeyDer::try_from(parse_pem_section(
            &key_pem,
            "-----BEGIN EC PRIVATE KEY-----",
            "-----END EC PRIVATE KEY-----",
        )?)
        .map_err(|e| anyhow::anyhow!("{e}"))?
    };

    let provider = Arc::new(rustls_rustcrypto::provider());
    let server_cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)?;
    Ok(TlsAcceptor::from(Arc::new(server_cfg)))
}

#[derive(Debug)]
struct SelfSignedAirDropVerifier;

impl ServerCertVerifier for SelfSignedAirDropVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::ED25519,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PKCS1_SHA256,
        ]
    }
}

fn build_airdrop_tls_connector() -> Result<TlsConnector> {
    let provider = Arc::new(rustls_rustcrypto::provider());
    let client_cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(SelfSignedAirDropVerifier))
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(client_cfg)))
}

async fn read_http_request<S: AsyncRead + Unpin>(stream: &mut S) -> Result<(String, String, Vec<u8>)> {
    let mut raw = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            bail!("EOF reading AirDrop HTTP headers");
        }
        raw.extend_from_slice(&tmp[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if raw.len() > 64 * 1024 {
            bail!("HTTP headers too large");
        }
    };

    let head = String::from_utf8_lossy(&raw[..header_end]);
    let mut lines = head.lines();
    let req_line = lines.next().context("missing HTTP request line")?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let mut content_len = 0usize;
    let mut is_chunked = false;
    let mut is_gzip = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("content-length") {
                content_len = val.parse().unwrap_or(0);
            } else if key.eq_ignore_ascii_case("transfer-encoding")
                && val.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            } else if key.eq_ignore_ascii_case("content-encoding")
                && val.to_ascii_lowercase().contains("gzip")
            {
                is_gzip = true;
            }
        }
    }

    let mut body = if is_chunked {
        decode_http_chunked_body(&raw[header_end + 4..], stream).await?
    } else {
        let mut b = raw[header_end + 4..].to_vec();
        while b.len() < content_len {
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                break;
            }
            b.extend_from_slice(&tmp[..n]);
        }
        b.truncate(content_len);
        b
    };

    if is_gzip || body.starts_with(&[0x1f, 0x8b]) {
        body = decompress_gzip_bytes(&body).await?;
    }
    Ok((method, path, body))
}

async fn decode_http_chunked_body<S: AsyncRead + Unpin>(
    initial: &[u8],
    stream: &mut S,
) -> Result<Vec<u8>> {
    let mut raw = initial.to_vec();
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut tmp = [0u8; 4096];

    loop {
        while raw[pos..].windows(2).position(|w| w == b"\r\n").is_none() {
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                bail!("EOF reading HTTP chunk size");
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        let crlf = raw[pos..].windows(2).position(|w| w == b"\r\n").unwrap();
        let size_line = String::from_utf8_lossy(&raw[pos..pos + crlf]);
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex_part, 16).context("invalid HTTP chunk size")?;
        pos += crlf + 2;
        if chunk_len == 0 {
            break;
        }
        while raw.len() < pos + chunk_len + 2 {
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                bail!("EOF reading HTTP chunk payload");
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len + 2;
    }
    Ok(out)
}

async fn decompress_gzip_bytes(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut child = tokio::process::Command::new("gzip")
        .arg("-dc")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .context("failed to invoke gzip -dc for compressed AirDrop payload")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes).await?;
        stdin.shutdown().await?;
    }
    let output = child.wait_with_output().await?;
    if !output.status.success() {
        bail!("gzip decompression failed");
    }
    Ok(output.stdout)
}

async fn write_http_response<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: &str,
    body: &[u8],
) -> Result<()> {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(hdr.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

async fn handle_airdrop_connection<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    config: QuickShareConfig,
    prompt_tx: mpsc::Sender<IncomingTransferPrompt>,
    event_tx: mpsc::Sender<TransferEvent>,
) -> Result<()> {
    let (_method, path, body) = read_http_request(&mut stream).await?;
    match path.as_str() {
        "/Discover" => {
            let mut resp = BTreeMap::new();
            resp.insert(
                "ReceiverComputerName".to_string(),
                PlistValue::String(config.device_name.clone()),
            );
            resp.insert(
                "ReceiverModelName".to_string(),
                PlistValue::String("QuickShareLinux".to_string()),
            );
            let encoded = encode_bplist(&PlistValue::Dict(resp));
            write_http_response(&mut stream, "200 OK", &encoded).await?;
        }
        "/Ask" => {
            let req = decode_bplist(&body).unwrap_or_else(|_| PlistValue::Dict(BTreeMap::new()));
            let mut sender_name = "Apple Device".to_string();
            let mut offers = Vec::new();
            if let PlistValue::Dict(map) = req {
                if let Some(PlistValue::String(s)) = map.get("SenderComputerName") {
                    sender_name = s.clone();
                }
                if let Some(PlistValue::Array(items)) = map.get("Files") {
                    for (idx, item) in items.iter().enumerate() {
                        if let PlistValue::Dict(fmap) = item {
                            let fname = match fmap.get("FileName") {
                                Some(PlistValue::String(s)) => s.clone(),
                                _ => format!("airdrop_{idx}"),
                            };
                            offers.push(FileOffer {
                                file_id: (idx as i64) + 1,
                                name: fname,
                                size: 0,
                                mime_type: "application/octet-stream".to_string(),
                            });
                        }
                    }
                }
                if let Some(PlistValue::Array(items)) = map.get("Items") {
                    for (idx, item) in items.iter().enumerate() {
                        if let PlistValue::String(s) = item {
                            offers.push(FileOffer {
                                file_id: (idx as i64) + 1000,
                                name: format!("AirDrop_Item_{idx}.txt"),
                                size: s.len() as u64,
                                mime_type: "text/plain".to_string(),
                            });
                        }
                    }
                }
            }
            if offers.is_empty() {
                offers.push(FileOffer {
                    file_id: 1,
                    name: "AirDrop Transfer".to_string(),
                    size: 0,
                    mime_type: "application/octet-stream".to_string(),
                });
            }

            let (tx, rx) = oneshot::channel();
            let _ = prompt_tx
                .send(IncomingTransferPrompt {
                    sender_id: "AIRD".to_string(),
                    sender_name,
                    pin_code: "AirDrop".to_string(),
                    files: offers,
                    decision_tx: tx,
                })
                .await;
            let accepted = rx.await.unwrap_or(false);
            if !accepted {
                write_http_response(&mut stream, "401 Unauthorized", &[]).await?;
                return Ok(());
            }
            let mut resp = BTreeMap::new();
            resp.insert(
                "ReceiverModelName".to_string(),
                PlistValue::String("QuickShareLinux".to_string()),
            );
            write_http_response(&mut stream, "200 OK", &encode_bplist(&PlistValue::Dict(resp))).await?;
        }
        "/Upload" => {
            let files = decode_cpio_odc(&body)?;
            fs::create_dir_all(&config.download_dir).await?;
            let mut saved = Vec::new();
            for (name, data) in files {
                let mut dest = config.download_dir.join(&name);
                if dest.exists() {
                    let stem = Path::new(&name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("file");
                    let ext = Path::new(&name).extension().and_then(|s| s.to_str());
                    let unique = match ext {
                        Some(e) => format!("{stem}_{}.{e}", uuid::Uuid::new_v4().simple()),
                        None => format!("{stem}_{}", uuid::Uuid::new_v4().simple()),
                    };
                    dest = config.download_dir.join(unique);
                }
                let mut f = File::create(&dest).await?;
                f.write_all(&data).await?;
                saved.push(dest);
            }
            write_http_response(&mut stream, "200 OK", &[]).await?;
            let _ = event_tx
                .send(TransferEvent::IncomingCompleted {
                    sender_name: "AirDrop".to_string(),
                    saved_paths: saved,
                })
                .await;
        }
        _ => {
            write_http_response(&mut stream, "404 Not Found", &[]).await?;
        }
    }
    Ok(())
}

/// Sends files to an AirDrop / Mosey peer using `POST /Discover`, `POST /Ask`, and `POST /Upload`.
pub async fn send_files_airdrop(
    config: &QuickShareConfig,
    target: &DiscoveredDevice,
    paths: &[PathBuf],
    event_tx: Option<mpsc::Sender<TransferEvent>>,
) -> Result<()> {
    let ip = target
        .addresses
        .iter()
        .copied()
        .find(|ip| ip.is_ipv4())
        .or_else(|| target.addresses.first().copied())
        .context("AirDrop peer has no IP address")?;

    async fn post_airdrop(
        ip: std::net::IpAddr,
        port: u16,
        path: &str,
        content_type: &str,
        body: &[u8],
    ) -> Result<u16> {
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: {ip}:{port}\r\nUser-Agent: AirDrop/1.0\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let tcp = TcpStream::connect((ip, port)).await?;
        let mut resp = Vec::new();
        if let Ok(connector) = build_airdrop_tls_connector()
            && let Ok(domain) = ServerName::try_from("QuickShareAirDrop")
            && let Ok(mut tls) = connector.connect(domain, tcp).await
        {
            tls.write_all(req.as_bytes()).await?;
            tls.write_all(body).await?;
            tls.flush().await?;
            let _ = tls.read_to_end(&mut resp).await;
        } else {
            let mut plain = TcpStream::connect((ip, port)).await?;
            plain.write_all(req.as_bytes()).await?;
            plain.write_all(body).await?;
            plain.flush().await?;
            let _ = plain.read_to_end(&mut resp).await;
        }
        let head = String::from_utf8_lossy(&resp);
        let code = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(500);
        Ok(code)
    }

    // 1. /Discover
    let mut disc = BTreeMap::new();
    disc.insert(
        "SenderComputerName".to_string(),
        PlistValue::String(config.device_name.clone()),
    );
    disc.insert(
        "SenderID".to_string(),
        PlistValue::String(config.endpoint_id.clone()),
    );
    let code = post_airdrop(
        ip,
        target.port,
        "/Discover",
        "application/octet-stream",
        &encode_bplist(&PlistValue::Dict(disc)),
    )
    .await?;
    if code >= 400 {
        bail!("AirDrop /Discover rejected with HTTP {code}");
    }

    // 2. /Ask
    let mut file_items = Vec::with_capacity(paths.len());
    let mut loaded_files = Vec::with_capacity(paths.len());
    for p in paths {
        let name = p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());
        let data = fs::read(p).await?;
        if let Some((still, video)) = extract_motion_photo_parts(&data) {
            let stem = Path::new(&name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("photo");
            let vid_name = format!("{stem}.mp4");
            for fname in [&name, &vid_name] {
                let mut fdict = BTreeMap::new();
                fdict.insert("FileName".to_string(), PlistValue::String(fname.clone()));
                fdict.insert(
                    "FileBomPath".to_string(),
                    PlistValue::String(format!("./{fname}")),
                );
                file_items.push(PlistValue::Dict(fdict));
            }
            loaded_files.push((name, still.to_vec()));
            loaded_files.push((vid_name, video.to_vec()));
        } else {
            let mut fdict = BTreeMap::new();
            fdict.insert("FileName".to_string(), PlistValue::String(name.clone()));
            fdict.insert(
                "FileBomPath".to_string(),
                PlistValue::String(format!("./{name}")),
            );
            file_items.push(PlistValue::Dict(fdict));
            loaded_files.push((name, data));
        }
    }
    let mut ask = BTreeMap::new();
    ask.insert(
        "SenderComputerName".to_string(),
        PlistValue::String(config.device_name.clone()),
    );
    ask.insert("Files".to_string(), PlistValue::Array(file_items));
    let code = post_airdrop(
        ip,
        target.port,
        "/Ask",
        "application/octet-stream",
        &encode_bplist(&PlistValue::Dict(ask)),
    )
    .await?;
    if code >= 400 {
        bail!("{} declined the AirDrop transfer (HTTP {code})", target.device_name);
    }

    // 3. /Upload (CPIO ODC archive)
    let cpio_refs: Vec<(&str, &[u8])> = loaded_files
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let cpio_bytes = encode_cpio_odc(&cpio_refs);
    let up_code = post_airdrop(
        ip,
        target.port,
        "/Upload",
        "application/x-cpio",
        &cpio_bytes,
    )
    .await?;
    if up_code >= 400 {
        bail!("AirDrop /Upload failed with HTTP {up_code}");
    }

    if let Some(tx) = &event_tx {
        let _ = tx
            .send(TransferEvent::OutgoingCompleted {
                target_name: target.device_name.clone(),
                file_count: paths.len(),
            })
            .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bplist_dict_roundtrip() {
        let mut dict = BTreeMap::new();
        dict.insert(
            "ReceiverComputerName".to_string(),
            PlistValue::String("NX00654".to_string()),
        );
        dict.insert("Flags".to_string(), PlistValue::Int(1019));
        dict.insert("Accept".to_string(), PlistValue::Bool(true));
        let encoded = encode_bplist(&PlistValue::Dict(dict.clone()));
        let decoded = decode_bplist(&encoded).expect("decode bplist");
        assert_eq!(decoded, PlistValue::Dict(dict));
    }

    #[test]
    fn cpio_odc_roundtrip() {
        let payload = b"hello airdrop";
        let archive = encode_cpio_odc(&[("note.txt", payload)]);
        let decoded = decode_cpio_odc(&archive).expect("decode cpio");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].0, "note.txt");
        assert_eq!(decoded[0].1, payload);
    }

    #[test]
    fn motion_photo_split_extracts_jpeg_and_mp4() {
        let mut fake = b"\xFF\xD8\xFF\xE1GCamera:MotionPhoto=\"1\"\xFF\xD9".to_vec();
        let mp4 = b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom";
        fake.extend_from_slice(mp4);
        let (jpg, vid) = extract_motion_photo_parts(&fake).expect("should split MotionPhoto");
        assert!(jpg.starts_with(b"\xFF\xD8"));
        assert_eq!(vid, mp4);
    }

    #[tokio::test]
    async fn airdrop_loopback_transfer() {
        let tmp = std::env::temp_dir().join(format!("qs_airdrop_{}", uuid::Uuid::new_v4()));
        let dl_dir = tmp.join("recv");
        fs::create_dir_all(&tmp).await.unwrap();
        let src = tmp.join("hello.txt");
        fs::write(&src, b"airdrop-payload-123").await.unwrap();

        let cfg = QuickShareConfig {
            device_name: "Ubuntu-Test".to_string(),
            download_dir: dl_dir.clone(),
            ..Default::default()
        };
        let (ptx, mut prx) = mpsc::channel(4);
        let (etx, mut erx) = mpsc::channel(4);
        let port = start_airdrop_receiver(cfg.clone(), ptx, etx).await.unwrap();

        tokio::spawn(async move {
            if let Some(p) = prx.recv().await {
                let _ = p.decision_tx.send(true);
            }
        });

        let target = DiscoveredDevice {
            endpoint_id: "AIRD".to_string(),
            device_name: "Ubuntu-Test".to_string(),
            device_type: crate::config::DeviceType::Laptop,
            addresses: vec![std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
            port,
            fullname: "airdrop._airdrop._tcp.local.".to_string(),
        };
        send_files_airdrop(&cfg, &target, &[src], None).await.unwrap();

        let ev = erx.recv().await.unwrap();
        match ev {
            TransferEvent::IncomingCompleted { saved_paths, .. } => {
                assert_eq!(saved_paths.len(), 1);
                let got = fs::read(&saved_paths[0]).await.unwrap();
                assert_eq!(got, b"airdrop-payload-123");
            }
            other => panic!("unexpected event: {other:?}"),
        }
        let _ = fs::remove_dir_all(&tmp).await;
    }
}
