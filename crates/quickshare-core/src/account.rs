use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const GOOGLE_CONTACTS_URL: &str =
    "https://people.googleapis.com/v1/people/me/connections?personFields=names,emailAddresses";

/// Persisted Google Account session used for Quick Share "Contacts" visibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAccount {
    pub email: String,
    pub display_name: String,
    pub subject: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_unix: u64,
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl GoogleAccount {
    pub fn is_expired(&self) -> bool {
        now_unix() + 60 >= self.expires_at_unix
    }
}

/// Summary of a Google Contact used for Contacts-only visibility matching.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedContact {
    pub display_name: String,
    pub email: String,
    pub secret_id_hash: Vec<u8>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

#[derive(Debug, Deserialize)]
struct UserInfoResponse {
    sub: String,
    email: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ConnectionsResponse {
    connections: Option<Vec<PersonEntry>>,
}

#[derive(Debug, Deserialize)]
struct PersonEntry {
    names: Option<Vec<NameEntry>>,
    #[serde(rename = "emailAddresses")]
    email_addresses: Option<Vec<EmailEntry>>,
}

#[derive(Debug, Deserialize)]
struct NameEntry {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EmailEntry {
    value: Option<String>,
}

/// Generates a PKCE `(verifier, challenge)` pair (`S256`).
pub fn generate_pkce_pair() -> (String, String) {
    let mut random_bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut random_bytes);
    let verifier = URL_SAFE_NO_PAD.encode(random_bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// Runs a local OAuth 2.0 PKCE loopback sign-in flow with Google.
///
/// Opens the system browser to Google's consent screen and listens on `127.0.0.1:<port>`
/// for the authorization code redirect.
pub async fn sign_in_with_google(
    client_id: &str,
    client_secret: Option<&str>,
) -> Result<GoogleAccount> {
    if client_id.trim().is_empty() {
        bail!(
            "Google OAuth Client ID is required. Set GOOGLE_CLIENT_ID or configure `google_client_id` in config.json."
        );
    }

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let (verifier, challenge) = generate_pkce_pair();
    let mut state_bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut state_bytes);
    let state = URL_SAFE_NO_PAD.encode(state_bytes);

    let scope = "openid email profile https://www.googleapis.com/auth/contacts.readonly";
    let auth_url = format!(
        "{GOOGLE_AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        url_encode(client_id),
        url_encode(&redirect_uri),
        url_encode(scope),
        url_encode(&challenge),
        url_encode(&state),
    );

    open_browser(&auth_url)?;

    let (mut stream, _) = listener.accept().await?;
    let mut buf = vec![0u8; 4096];
    let n = stream.read(&mut buf).await?;
    let request = String::from_utf8_lossy(&buf[..n]);

    let first_line = request.lines().next().unwrap_or_default();
    let path = first_line.split_whitespace().nth(1).unwrap_or_default();
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or_default();

    let mut code = None;
    let mut recv_state = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "code" => code = Some(url_decode(v)),
                "state" => recv_state = Some(url_decode(v)),
                _ => {}
            }
        }
    }

    let html_response = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<html><body><h2>Quick Share signed in</h2><p>You can close this tab and return to Quick Share.</p></body></html>";
    let _ = stream.write_all(html_response.as_bytes()).await;

    if recv_state.as_deref() != Some(state.as_str()) {
        bail!("OAuth state mismatch");
    }
    let auth_code = code.context("OAuth callback did not contain an authorization code")?;

    let mut form_body = format!(
        "code={}&client_id={}&redirect_uri={}&code_verifier={}&grant_type=authorization_code",
        url_encode(&auth_code),
        url_encode(client_id),
        url_encode(&redirect_uri),
        url_encode(&verifier),
    );
    if let Some(secret) = client_secret {
        form_body.push_str(&format!("&client_secret={}", url_encode(secret)));
    }

    let token_res: TokenResponse = curl_json_post(GOOGLE_TOKEN_URL, &form_body).await?;
    let userinfo: UserInfoResponse =
        curl_json_get(GOOGLE_USERINFO_URL, &token_res.access_token).await?;

    Ok(GoogleAccount {
        email: userinfo.email.unwrap_or_else(|| "unknown@google".into()),
        display_name: userinfo.name.unwrap_or_else(|| "Google User".into()),
        subject: userinfo.sub,
        access_token: token_res.access_token,
        refresh_token: token_res.refresh_token,
        expires_at_unix: now_unix() + token_res.expires_in,
        client_id: client_id.to_string(),
        client_secret: client_secret.map(ToOwned::to_owned),
    })
}

/// Fetches the user's Google Contacts for `Contacts` visibility matching.
pub async fn fetch_trusted_contacts(account: &GoogleAccount) -> Result<Vec<TrustedContact>> {
    let res: ConnectionsResponse =
        curl_json_get(GOOGLE_CONTACTS_URL, &account.access_token).await?;

    let mut out = Vec::new();
    for person in res.connections.unwrap_or_default() {
        let name = person
            .names
            .and_then(|mut v| v.pop())
            .and_then(|n| n.display_name)
            .unwrap_or_default();
        for email_entry in person.email_addresses.unwrap_or_default() {
            if let Some(email) = email_entry.value {
                let hash = Sha256::digest(email.to_lowercase().as_bytes()).to_vec();
                out.push(TrustedContact {
                    display_name: if name.is_empty() { email.clone() } else { name.clone() },
                    email,
                    secret_id_hash: hash,
                });
            }
        }
    }
    Ok(out)
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn curl_json_post<T: for<'de> Deserialize<'de>>(url: &str, form_body: &str) -> Result<T> {
    let output = tokio::process::Command::new("curl")
        .args(["-fsSL", "-X", "POST", "-d", form_body, url])
        .output()
        .await
        .context("failed to execute curl")?;
    if !output.status.success() {
        bail!("HTTP POST to {url} failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

async fn curl_json_get<T: for<'de> Deserialize<'de>>(url: &str, bearer_token: &str) -> Result<T> {
    let output = tokio::process::Command::new("curl")
        .args([
            "-fsSL",
            "-H",
            &format!("Authorization: Bearer {bearer_token}"),
            url,
        ])
        .output()
        .await
        .context("failed to execute curl")?;
    if !output.status.success() {
        bail!("HTTP GET from {url} failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn open_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };

    cmd.spawn().context("failed to launch browser for Google sign-in")?;
    Ok(())
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(val) = u8::from_str_radix(hex_str, 16)
            {
                out.push(val);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_pair_is_valid_base64url() {
        let (verifier, challenge) = generate_pkce_pair();
        assert!(!verifier.is_empty());
        assert!(!challenge.is_empty());
        assert_ne!(verifier, challenge);
    }
}
