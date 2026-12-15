use crate::proto::{
    self, CipherCommitment, DeviceToDeviceMessage, EcP256PublicKey, GcmMetadata, GenericPublicKey,
    HeaderAndBody, OfflineFrame, SecureMessage, SecureMessageHeader, SharingFrame,
    Ukey2ClientFinished, Ukey2ClientInit, Ukey2Message, Ukey2ServerInit, ukey2_type,
};
use aes::Aes256;
use anyhow::{Context, Result, bail};
use bytes::{BufMut, BytesMut};
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use p256::ecdh::EphemeralSecret;
use p256::elliptic_curve::rand_core::{OsRng, RngCore};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::pkcs8::DecodePublicKey;
use p256::{EncodedPoint, PublicKey};
use prost::Message;
use sha2::{Digest, Sha256, Sha512};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

type Aes256CbcEnc = cbc::Encryptor<Aes256>;
type Aes256CbcDec = cbc::Decryptor<Aes256>;
type HmacSha256 = Hmac<Sha256>;

/// Maximum wire frame size (16 MiB) to guard against malformed length prefixes.
const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;
const P256_SHA512_CIPHER: i32 = 100;
const SIG_HMAC_SHA256: i32 = 1;
const ENC_AES_256_CBC: i32 = 2;

/// High-level file metadata offered in a Quick Share Introduction.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FileOffer {
    pub file_id: i64,
    pub name: String,
    pub size: u64,
    pub mime_type: String,
}

/// Cryptographic session keys derived from UKEY2 (P-256 ECDH + HKDF-SHA256).
#[derive(Debug, Clone)]
pub struct SessionKeys {
    pub encrypt_key: [u8; 32],
    pub decrypt_key: [u8; 32],
    pub send_hmac_key: [u8; 32],
    pub recv_hmac_key: [u8; 32],
    pub pin_code: String,
    pub encode_seq: std::sync::Arc<std::sync::atomic::AtomicI32>,
}

impl SessionKeys {
    /// Derives symmetric encryption/MAC keys and a 4-digit auth PIN from the UKEY2 shared secret
    /// and the raw `ClientInit` + `ServerInit` handshake transcript.
    pub fn derive_ukey2(
        shared_secret: &[u8],
        client_init_bytes: &[u8],
        server_init_bytes: &[u8],
        is_initiator: bool,
    ) -> Result<Self> {
        let mut transcript = Vec::with_capacity(client_init_bytes.len() + server_init_bytes.len());
        transcript.extend_from_slice(client_init_bytes);
        transcript.extend_from_slice(server_init_bytes);

        // google/ukey2 hashes the raw ECDH X-coordinate with SHA-256 before HKDF.
        let ikm = Sha256::digest(shared_secret);

        let hk_master = Hkdf::<Sha256>::new(Some(b"UKEY2 v1 next"), &ikm);
        let mut next_secret = [0u8; 32];
        hk_master
            .expand(&transcript, &mut next_secret)
            .map_err(|e| anyhow::anyhow!("hkdf expand next_secret failed: {e}"))?;

        let hk_auth = Hkdf::<Sha256>::new(Some(b"UKEY2 v1 auth"), &ikm);
        let mut auth_bytes = [0u8; 4];
        hk_auth
            .expand(&transcript, &mut auth_bytes)
            .map_err(|e| anyhow::anyhow!("hkdf expand auth_bytes failed: {e}"))?;
        let pin_code = format!("{:04}", u32::from_be_bytes(auth_bytes) % 10000);

        let d2d_salt = Sha256::digest(b"D2D");
        let hk_d2d = Hkdf::<Sha256>::new(Some(&d2d_salt), &next_secret);
        let mut client_d2d = [0u8; 32];
        let mut server_d2d = [0u8; 32];
        hk_d2d
            .expand(b"client", &mut client_d2d)
            .map_err(|e| anyhow::anyhow!("hkdf expand client d2d failed: {e}"))?;
        hk_d2d
            .expand(b"server", &mut server_d2d)
            .map_err(|e| anyhow::anyhow!("hkdf expand server d2d failed: {e}"))?;

        let sm_salt = Sha256::digest(b"SecureMessage");
        let hk_client = Hkdf::<Sha256>::new(Some(&sm_salt), &client_d2d);
        let hk_server = Hkdf::<Sha256>::new(Some(&sm_salt), &server_d2d);

        let mut client_enc = [0u8; 32];
        let mut server_enc = [0u8; 32];
        let mut client_mac = [0u8; 32];
        let mut server_mac = [0u8; 32];

        hk_client
            .expand(b"ENC:2", &mut client_enc)
            .map_err(|e| anyhow::anyhow!("hkdf expand failed: {e}"))?;
        hk_server
            .expand(b"ENC:2", &mut server_enc)
            .map_err(|e| anyhow::anyhow!("hkdf expand failed: {e}"))?;
        hk_client
            .expand(b"SIG:1", &mut client_mac)
            .map_err(|e| anyhow::anyhow!("hkdf expand failed: {e}"))?;
        hk_server
            .expand(b"SIG:1", &mut server_mac)
            .map_err(|e| anyhow::anyhow!("hkdf expand failed: {e}"))?;

        let (encrypt_key, decrypt_key, send_hmac_key, recv_hmac_key) = if is_initiator {
            (client_enc, server_enc, client_mac, server_mac)
        } else {
            (server_enc, client_enc, server_mac, client_mac)
        };

        Ok(Self {
            encrypt_key,
            decrypt_key,
            send_hmac_key,
            recv_hmac_key,
            pin_code,
            encode_seq: std::sync::Arc::new(std::sync::atomic::AtomicI32::new(1)),
        })
    }

    /// Encrypts a plaintext payload into a `D2DConnectionContextV1` `SecureMessage`
    /// (`DeviceToDeviceMessage` + `GcmMetadata` + AES-256-CBC + HMAC-SHA256).
    pub fn encrypt_secure_message(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let seq = self
            .encode_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d2d_bytes = DeviceToDeviceMessage {
            message: Some(plaintext.to_vec()),
            sequence_number: Some(seq),
        }
        .encode_to_vec();

        let mut iv = [0u8; 16];
        OsRng.fill_bytes(&mut iv);

        let mut buf = vec![0u8; d2d_bytes.len() + 16];
        buf[..d2d_bytes.len()].copy_from_slice(&d2d_bytes);
        let ciphertext = Aes256CbcEnc::new(&self.encrypt_key.into(), &iv.into())
            .encrypt_padded_mut::<Pkcs7>(&mut buf, d2d_bytes.len())
            .map_err(|e| anyhow::anyhow!("AES-256-CBC encryption failed: {e}"))?
            .to_vec();

        let gcm_meta = GcmMetadata {
            r#type: Some(13), // DEVICE_TO_DEVICE_MESSAGE = 13 (0x0d) verified from Pixel SecureMessageHeader
            version: Some(1),
        }
        .encode_to_vec();

        let header_and_body = HeaderAndBody {
            header: Some(SecureMessageHeader {
                signature_scheme: Some(SIG_HMAC_SHA256),
                encryption_scheme: Some(ENC_AES_256_CBC),
                verification_key_id: None,
                decryption_key_id: None,
                iv: Some(iv.to_vec()),
                public_metadata: Some(gcm_meta),
                associated_data_length: None,
            }),
            body: Some(ciphertext),
        }
        .encode_to_vec();

        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.send_hmac_key)?;
        mac.update(&header_and_body);
        let signature = mac.finalize().into_bytes().to_vec();

        Ok(SecureMessage {
            header_and_body: Some(header_and_body),
            signature: Some(signature),
        }
        .encode_to_vec())
    }

    /// Verifies HMAC-SHA256, decrypts a `SecureMessage`, and unwraps `DeviceToDeviceMessage`.
    pub fn decrypt_secure_message(&self, encoded: &[u8]) -> Result<Vec<u8>> {
        let msg = SecureMessage::decode(encoded).context("invalid SecureMessage protobuf")?;
        let hab_bytes = msg
            .header_and_body
            .as_deref()
            .context("SecureMessage missing header_and_body")?;
        let sig = msg
            .signature
            .as_deref()
            .context("SecureMessage missing signature")?;

        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.recv_hmac_key)?;
        mac.update(hab_bytes);
        mac.verify_slice(sig)
            .map_err(|_| anyhow::anyhow!("SecureMessage HMAC verification failed"))?;

        let hab = HeaderAndBody::decode(hab_bytes)?;
        tracing::debug!(
            sig_scheme = ?hab.header.as_ref().and_then(|h| h.signature_scheme),
            enc_scheme = ?hab.header.as_ref().and_then(|h| h.encryption_scheme),
            public_meta_hex = ?hab.header.as_ref().and_then(|h| h.public_metadata.as_ref()).map(|b| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join("")),
            assoc_len = ?hab.header.as_ref().and_then(|h| h.associated_data_length),
            "Decoded peer SecureMessageHeader"
        );
        let iv = hab
            .header
            .and_then(|h| h.iv)
            .context("SecureMessage missing IV")?;
        if iv.len() != 16 {
            bail!("invalid IV length: {}", iv.len());
        }
        let mut body = hab.body.context("SecureMessage missing body")?;

        let iv_arr: [u8; 16] = iv.try_into().unwrap();
        let plaintext = Aes256CbcDec::new(&self.decrypt_key.into(), &iv_arr.into())
            .decrypt_padded_mut::<Pkcs7>(&mut body)
            .map_err(|e| anyhow::anyhow!("AES-256-CBC decryption failed: {e}"))?;

        if let Ok(d2d) = DeviceToDeviceMessage::decode(plaintext)
            && let Some(inner) = d2d.message
        {
            return Ok(inner);
        }

        Ok(plaintext.to_vec())
    }
}

/// Performs the UKEY2 P-256 handshake over any framed async stream (TCP or Bluetooth RFCOMM).
pub async fn perform_ukey2_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    is_initiator: bool,
) -> Result<SessionKeys> {
    let secret = EphemeralSecret::random(&mut OsRng);
    let public = PublicKey::from(&secret);
    let generic_pk = encode_generic_p256_public_key(&public)?;

    let mut random_nonce = vec![0u8; 32];
    OsRng.fill_bytes(&mut random_nonce);

    if is_initiator {
        let client_finished = Ukey2Message {
            message_type: Some(ukey2_type::CLIENT_FINISH),
            message_data: Some(
                Ukey2ClientFinished {
                    public_key: Some(generic_pk),
                }
                .encode_to_vec(),
            ),
        }
        .encode_to_vec();

        let commitment = Sha512::digest(&client_finished).to_vec();
        let client_init = Ukey2Message {
            message_type: Some(ukey2_type::CLIENT_INIT),
            message_data: Some(
                Ukey2ClientInit {
                    version: Some(1),
                    random: Some(random_nonce),
                    cipher_commitments: vec![CipherCommitment {
                        handshake_cipher: Some(P256_SHA512_CIPHER),
                        commitment: Some(commitment),
                    }],
                    next_protocol: Some("AES_256_CBC-HMAC_SHA256".to_string()),
                }
                .encode_to_vec(),
            ),
        }
        .encode_to_vec();

        write_raw_frame(stream, &client_init).await?;
        let server_init_bytes = read_raw_frame(stream).await?;
        let server_msg = Ukey2Message::decode(server_init_bytes.as_slice())?;
        if server_msg.message_type != Some(ukey2_type::SERVER_INIT) {
            bail!("expected Ukey2ServerInit");
        }
        let server_init = Ukey2ServerInit::decode(
            server_msg
                .message_data
                .as_deref()
                .context("missing ServerInit data")?,
        )?;

        write_raw_frame(stream, &client_finished).await?;

        let peer_pub = parse_p256_public_key(
            server_init
                .public_key
                .as_deref()
                .context("ServerInit missing public key")?,
        )?;
        let shared = secret.diffie_hellman(&peer_pub);
        SessionKeys::derive_ukey2(
            shared.raw_secret_bytes().as_slice(),
            &client_init,
            &server_init_bytes,
            true,
        )
    } else {
        let client_init_bytes = read_raw_frame(stream).await?;
        let client_msg = Ukey2Message::decode(client_init_bytes.as_slice())?;
        if client_msg.message_type != Some(ukey2_type::CLIENT_INIT) {
            bail!("expected Ukey2ClientInit");
        }
        let client_init = Ukey2ClientInit::decode(
            client_msg
                .message_data
                .as_deref()
                .context("missing ClientInit data")?,
        )?;
        let expected_commitment = client_init
            .cipher_commitments
            .iter()
            .find(|c| c.handshake_cipher == Some(P256_SHA512_CIPHER))
            .and_then(|c| c.commitment.clone())
            .context("client did not offer P256_SHA512 cipher")?;

        let server_init_bytes = Ukey2Message {
            message_type: Some(ukey2_type::SERVER_INIT),
            message_data: Some(
                Ukey2ServerInit {
                    version: Some(1),
                    random: Some(random_nonce),
                    handshake_cipher: Some(P256_SHA512_CIPHER),
                    public_key: Some(generic_pk),
                }
                .encode_to_vec(),
            ),
        }
        .encode_to_vec();

        write_raw_frame(stream, &server_init_bytes).await?;

        let client_finished_bytes = read_raw_frame(stream).await?;
        let actual_commitment = Sha512::digest(&client_finished_bytes);
        if actual_commitment.as_slice() != expected_commitment.as_slice() {
            bail!("UKEY2 ClientFinished commitment mismatch");
        }
        let finished_msg = Ukey2Message::decode(client_finished_bytes.as_slice())?;
        if finished_msg.message_type != Some(ukey2_type::CLIENT_FINISH) {
            bail!("expected Ukey2ClientFinished");
        }
        let finished = Ukey2ClientFinished::decode(
            finished_msg
                .message_data
                .as_deref()
                .context("missing ClientFinished data")?,
        )?;

        let peer_pub = parse_p256_public_key(
            finished
                .public_key
                .as_deref()
                .context("ClientFinished missing public key")?,
        )?;
        let shared = secret.diffie_hellman(&peer_pub);
        SessionKeys::derive_ukey2(
            shared.raw_secret_bytes().as_slice(),
            &client_init_bytes,
            &server_init_bytes,
            false,
        )
    }
}

/// Encodes a P-256 public key as a `securemessage.GenericPublicKey` protobuf.
pub fn encode_generic_p256_public_key(public: &PublicKey) -> Result<Vec<u8>> {
    let point = public.to_encoded_point(false);
    let x = point.x().context("missing X coordinate")?.to_vec();
    let y = point.y().context("missing Y coordinate")?.to_vec();
    Ok(GenericPublicKey {
        r#type: Some(1), // EC_P256
        ec_p256_public_key: Some(EcP256PublicKey {
            x: Some(to_signed_twos_complement(&x)),
            y: Some(to_signed_twos_complement(&y)),
        }),
    }
    .encode_to_vec())
}

fn to_signed_twos_complement(unsigned_be: &[u8]) -> Vec<u8> {
    if unsigned_be.first().is_some_and(|b| b & 0x80 != 0) {
        let mut out = Vec::with_capacity(unsigned_be.len() + 1);
        out.push(0x00);
        out.extend_from_slice(unsigned_be);
        out
    } else {
        unsigned_be.to_vec()
    }
}

fn normalize_coord_32(bytes: &[u8]) -> Result<[u8; 32]> {
    let trimmed = if bytes.len() == 33 && bytes[0] == 0x00 {
        &bytes[1..]
    } else {
        bytes
    };
    if trimmed.len() > 32 {
        bail!("P-256 coordinate too long: {} bytes", bytes.len());
    }
    let mut out = [0u8; 32];
    let start = 32 - trimmed.len();
    out[start..].copy_from_slice(trimmed);
    Ok(out)
}

fn parse_p256_public_key(bytes: &[u8]) -> Result<PublicKey> {
    if let Ok(generic) = GenericPublicKey::decode(bytes)
        && let Some(ec) = generic.ec_p256_public_key
        && let (Some(x_raw), Some(y_raw)) = (ec.x, ec.y)
    {
        let x = normalize_coord_32(&x_raw)?;
        let y = normalize_coord_32(&y_raw)?;
        let mut sec1 = [0u8; 65];
        sec1[0] = 0x04;
        sec1[1..33].copy_from_slice(&x);
        sec1[33..65].copy_from_slice(&y);
        if let Ok(pk) = PublicKey::from_sec1_bytes(&sec1) {
            return Ok(pk);
        }
    }
    if let Ok(pk) = PublicKey::from_public_key_der(bytes) {
        return Ok(pk);
    }
    if let Ok(point) = EncodedPoint::from_bytes(bytes)
        && let Ok(pk) = PublicKey::from_sec1_bytes(point.as_bytes())
    {
        return Ok(pk);
    }
    bail!("invalid peer P-256 public key")
}

/// Writes a 4-byte big-endian length-prefixed frame to the stream.
pub async fn write_raw_frame<S: AsyncWrite + Unpin>(stream: &mut S, payload: &[u8]) -> Result<()> {
    if payload.len() > MAX_FRAME_LEN {
        bail!("frame too large: {} bytes", payload.len());
    }
    let mut buf = BytesMut::with_capacity(4 + payload.len());
    buf.put_u32(payload.len() as u32);
    buf.put_slice(payload);
    stream.write_all(&buf).await?;
    Ok(())
}

/// Reads a 4-byte big-endian length-prefixed frame from the stream.
pub async fn read_raw_frame<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Vec<u8>> {
    let len = stream.read_u32().await? as usize;
    if len > MAX_FRAME_LEN {
        bail!("incoming frame exceeds limit: {len} bytes");
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await?;
    Ok(buf)
}

pub async fn write_offline_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    frame: &OfflineFrame,
) -> Result<()> {
    write_raw_frame(stream, &frame.encode_to_vec()).await
}

pub async fn read_offline_frame<S: AsyncRead + Unpin>(stream: &mut S) -> Result<OfflineFrame> {
    let raw = read_raw_frame(stream).await?;
    Ok(OfflineFrame::decode(raw.as_slice())?)
}

/// Encrypts an `OfflineFrame` inside a `SecureMessage` (used for all frames after UKEY2 + `ConnectionResponse`).
pub async fn write_encrypted_offline_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    keys: &SessionKeys,
    frame: &OfflineFrame,
) -> Result<()> {
    let encrypted = keys.encrypt_secure_message(&frame.encode_to_vec())?;
    write_raw_frame(stream, &encrypted).await
}

/// Reads a `SecureMessage`-encrypted `OfflineFrame`, falling back to plaintext if unencrypted.
pub async fn read_encrypted_offline_frame<S: AsyncRead + Unpin>(
    stream: &mut S,
    keys: &SessionKeys,
) -> Result<OfflineFrame> {
    let raw = read_raw_frame(stream).await?;
    match keys.decrypt_secure_message(&raw) {
        Ok(plaintext) => return Ok(OfflineFrame::decode(plaintext.as_slice())?),
        Err(err) => {
            tracing::debug!(?err, len = raw.len(), "decrypt_secure_message failed; trying plaintext OfflineFrame");
        }
    }
    Ok(OfflineFrame::decode(raw.as_slice())?)
}

/// Wraps a `SharingFrame` inside a `PayloadTransfer` `OfflineFrame` encrypted with `SecureMessage`.
/// Sends the data chunk (`flags = 0`) followed by the trailing `LAST_CHUNK` marker (`flags = 1`),
/// matching Android Nearby Connections' `PayloadManager` framing.
pub async fn write_encrypted_sharing_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    keys: &SessionKeys,
    payload_id: i64,
    frame: &SharingFrame,
) -> Result<()> {
    let body = frame.encode_to_vec();
    let total = body.len() as i64;
    let header = proto::PayloadHeader {
        id: Some(payload_id),
        r#type: Some(proto::payload_type::BYTES),
        total_size: Some(total),
        is_sensitive: Some(false),
        file_name: None,
        parent_folder: None,
    };

    let data_frame = OfflineFrame {
        version: Some(1),
        v1: Some(proto::V1Frame {
            r#type: Some(proto::frame_type::PAYLOAD_TRANSFER),
            payload_transfer: Some(proto::PayloadTransferFrame {
                packet_type: Some(proto::packet_type::DATA),
                payload_header: Some(header.clone()),
                payload_chunk: Some(proto::PayloadChunk {
                    flags: Some(0),
                    offset: Some(0),
                    body: Some(body),
                }),
                control_message: None,
            }),
            ..Default::default()
        }),
    };
    write_encrypted_offline_frame(stream, keys, &data_frame).await?;

    let end_frame = OfflineFrame {
        version: Some(1),
        v1: Some(proto::V1Frame {
            r#type: Some(proto::frame_type::PAYLOAD_TRANSFER),
            payload_transfer: Some(proto::PayloadTransferFrame {
                packet_type: Some(proto::packet_type::DATA),
                payload_header: Some(header),
                payload_chunk: Some(proto::PayloadChunk {
                    flags: Some(proto::chunk_flags::LAST_CHUNK),
                    offset: Some(total),
                    body: Some(Vec::new()),
                }),
                control_message: None,
            }),
            ..Default::default()
        }),
    };
    write_encrypted_offline_frame(stream, keys, &end_frame).await
}

/// Reads an encrypted `PayloadTransfer` `OfflineFrame` (reassembling multi-chunk
/// `BYTES` payloads until `LAST_CHUNK` or `total_size`) and decodes its inner `SharingFrame`,
/// skipping non-data control frames such as `KEEP_ALIVE` or `BANDWIDTH_UPGRADE_NEGOTIATION`.
pub async fn read_encrypted_sharing_frame<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    keys: &SessionKeys,
) -> Result<SharingFrame> {
    let mut payload_buf: Vec<u8> = Vec::new();
    let mut expected_id: Option<i64> = None;
    let mut expected_size: Option<usize> = None;

    loop {
        let offline = read_encrypted_offline_frame(stream, keys).await?;
        let Some(v1) = offline.v1 else {
            continue;
        };
        match v1.r#type {
            Some(proto::frame_type::PAYLOAD_TRANSFER) => {
                let pt = v1
                    .payload_transfer
                    .context("PAYLOAD_TRANSFER missing payload_transfer body")?;
                if pt.packet_type != Some(proto::packet_type::DATA) {
                    continue;
                }
                if let Some(hdr) = &pt.payload_header {
                    if expected_id.is_none() {
                        expected_id = hdr.id;
                        expected_size = hdr.total_size.map(|s| s.max(0) as usize);
                    }
                }
                if let Some(chunk) = pt.payload_chunk {
                    if let Some(body) = chunk.body {
                        payload_buf.extend_from_slice(&body);
                    }
                    let is_last = (chunk.flags.unwrap_or(0) & proto::chunk_flags::LAST_CHUNK) != 0;
                    let reached_total = expected_size.is_some_and(|sz| sz > 0 && payload_buf.len() >= sz);
                    if (is_last || reached_total) && !payload_buf.is_empty() {
                        return Ok(SharingFrame::decode(payload_buf.as_slice())?);
                    }
                }
            }
            Some(proto::frame_type::KEEP_ALIVE) => {
                let seq = v1.keep_alive.and_then(|k| k.seq_num);
                let ack = OfflineFrame {
                    version: Some(1),
                    v1: Some(proto::V1Frame {
                        r#type: Some(proto::frame_type::KEEP_ALIVE),
                        keep_alive: Some(proto::KeepAliveFrame {
                            ack: Some(true),
                            seq_num: seq,
                        }),
                        ..Default::default()
                    }),
                };
                let _ = write_encrypted_offline_frame(stream, keys, &ack).await;
                continue;
            }
            Some(proto::frame_type::DISCONNECTION) => {
                bail!("peer sent DISCONNECTION OfflineFrame");
            }
            other => {
                tracing::debug!(frame_type = ?other, "Skipping non-payload OfflineFrame while waiting for SharingFrame");
                continue;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ukey2_keys_and_secure_message_roundtrip() {
        let secret = [42u8; 32];
        let c_init = b"client-init-bytes";
        let s_init = b"server-init-bytes";
        let initiator = SessionKeys::derive_ukey2(&secret, c_init, s_init, true).unwrap();
        let responder = SessionKeys::derive_ukey2(&secret, c_init, s_init, false).unwrap();

        assert_eq!(initiator.pin_code, responder.pin_code);
        assert_eq!(initiator.pin_code.len(), 4);

        let payload = b"hello quickshare";
        let encrypted = initiator.encrypt_secure_message(payload).unwrap();
        let decrypted = responder.decrypt_secure_message(&encrypted).unwrap();
        assert_eq!(decrypted, payload);
    }

    #[test]
    fn generic_public_key_roundtrip() {
        let secret = EphemeralSecret::random(&mut OsRng);
        let public = PublicKey::from(&secret);
        let encoded = encode_generic_p256_public_key(&public).unwrap();
        let decoded = parse_p256_public_key(&encoded).unwrap();
        assert_eq!(public, decoded);
    }
}
