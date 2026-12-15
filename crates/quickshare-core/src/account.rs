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
    "https://people.googleapis.com/v1/people/me/connections?personFields=names,emailAddresses,phoneNumbers&pageSize=1000";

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
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PersonEntry {
    names: Option<Vec<NameEntry>>,
    #[serde(rename = "emailAddresses")]
    email_addresses: Option<Vec<EmailEntry>>,
    #[serde(rename = "phoneNumbers")]
    phone_numbers: Option<Vec<PhoneEntry>>,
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

#[derive(Debug, Deserialize)]
struct PhoneEntry {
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

    let (mut stream, _) = tokio::time::timeout(
        std::time::Duration::from_secs(300),
        listener.accept(),
    )
    .await
    .context("Google sign-in timed out after 5 minutes")??;
    let mut buf = vec![0u8; 4096];
    let n = stream.read(&mut buf).await?;
    let request = String::from_utf8_lossy(&buf[..n]);

    let first_line = request.lines().next().unwrap_or_default();
    let path = first_line.split_whitespace().nth(1).unwrap_or_default();
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or_default();

    let mut code = None;
    let mut recv_state = None;
    let mut oauth_error = None;
    let mut oauth_error_desc = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "code" => code = Some(url_decode(v)),
                "state" => recv_state = Some(url_decode(v)),
                "error" => oauth_error = Some(url_decode(v)),
                "error_description" => oauth_error_desc = Some(url_decode(v)),
                _ => {}
            }
        }
    }

    if let Some(err) = oauth_error {
        let desc = oauth_error_desc.unwrap_or_else(|| err.clone());
        let html_err = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
            <!doctype html><html><body style=\"margin:0;background:#1c1c1e;color:#f1f3f4;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;\">\
            <div style=\"background:#252528;border:1px solid #3c4043;border-radius:18px;padding:28px 32px;max-width:420px;text-align:center;\">\
            <h2 style=\"margin:0 0 8px;color:#f28b82;\">Sign-in cancelled</h2>\
            <p style=\"margin:0;color:#9aa0a6;font-size:14px;\">{}</p>\
            </div></body></html>",
            html_escape(&desc)
        );
        let _ = stream.write_all(html_err.as_bytes()).await;
        bail!("Google OAuth error: {desc}");
    }

    if recv_state.as_deref() != Some(state.as_str()) {
        let html_err = "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
            <!doctype html><html><body style=\"margin:0;background:#1c1c1e;color:#f1f3f4;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;\">\
            <div style=\"background:#252528;border:1px solid #3c4043;border-radius:18px;padding:28px 32px;max-width:420px;text-align:center;\">\
            <h2 style=\"margin:0 0 8px;color:#f28b82;\">Security check failed</h2>\
            <p style=\"margin:0;color:#9aa0a6;font-size:14px;\">OAuth state mismatch. Please retry sign-in from Quick Share.</p>\
            </div></body></html>";
        let _ = stream.write_all(html_err.as_bytes()).await;
        bail!("OAuth state mismatch");
    }

    let html_response = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
        <!doctype html><html><body style=\"margin:0;background:#1c1c1e;color:#f1f3f4;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;\">\
        <div style=\"background:#252528;border:1px solid #3c4043;border-radius:18px;padding:28px 32px;max-width:420px;text-align:center;\">\
        <h2 style=\"margin:0 0 8px;color:#a8c7fa;\">Quick Share signed in</h2>\
        <p style=\"margin:0;color:#9aa0a6;font-size:14px;\">Google Account connected. You can close this tab and return to Quick Share.</p>\
        </div></body></html>";
    let _ = stream.write_all(html_response.as_bytes()).await;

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

/// Refreshes an expired `GoogleAccount` using its OAuth 2.0 `refresh_token`.
pub async fn refresh_access_token(account: &GoogleAccount) -> Result<GoogleAccount> {
    let refresh = account
        .refresh_token
        .as_deref()
        .context("No refresh token available; please sign in again")?;
    let mut form_body = format!(
        "refresh_token={}&client_id={}&grant_type=refresh_token",
        url_encode(refresh),
        url_encode(&account.client_id),
    );
    if let Some(secret) = &account.client_secret {
        form_body.push_str(&format!("&client_secret={}", url_encode(secret)));
    }
    let token_res: TokenResponse = curl_json_post(GOOGLE_TOKEN_URL, &form_body).await?;
    Ok(GoogleAccount {
        email: account.email.clone(),
        display_name: account.display_name.clone(),
        subject: account.subject.clone(),
        access_token: token_res.access_token,
        refresh_token: token_res.refresh_token.or_else(|| account.refresh_token.clone()),
        expires_at_unix: now_unix() + token_res.expires_in,
        client_id: account.client_id.clone(),
        client_secret: account.client_secret.clone(),
    })
}

/// Returns a valid `GoogleAccount`, automatically refreshing the access token if expired.
pub async fn ensure_fresh_account(account: &GoogleAccount) -> Result<GoogleAccount> {
    if account.is_expired() {
        refresh_access_token(account).await
    } else {
        Ok(account.clone())
    }
}

/// Fetches the user's Google Contacts (emails + phone numbers) for `Contacts` visibility matching.
pub async fn fetch_trusted_contacts(account: &GoogleAccount) -> Result<Vec<TrustedContact>> {
    let fresh = ensure_fresh_account(account).await.unwrap_or_else(|_| account.clone());
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;

    loop {
        let url = match &page_token {
            Some(tok) => format!("{GOOGLE_CONTACTS_URL}&pageToken={}", url_encode(tok)),
            None => GOOGLE_CONTACTS_URL.to_string(),
        };
        let res: ConnectionsResponse = curl_json_get(&url, &fresh.access_token).await?;
        for person in res.connections.unwrap_or_default() {
            let name = person
                .names
                .and_then(|mut v| v.pop())
                .and_then(|n| n.display_name)
                .unwrap_or_default();
            for email_entry in person.email_addresses.unwrap_or_default() {
                if let Some(email) = email_entry.value {
                    let hash = Sha256::digest(email.trim().to_lowercase().as_bytes()).to_vec();
                    out.push(TrustedContact {
                        display_name: if name.is_empty() { email.clone() } else { name.clone() },
                        email,
                        secret_id_hash: hash,
                    });
                }
            }
            for phone_entry in person.phone_numbers.unwrap_or_default() {
                if let Some(phone) = phone_entry.value {
                    let norm = normalize_phone_for_hash(&phone);
                    if !norm.is_empty() {
                        let hash = Sha256::digest(norm.as_bytes()).to_vec();
                        out.push(TrustedContact {
                            display_name: if name.is_empty() { phone.clone() } else { name.clone() },
                            email: norm,
                            secret_id_hash: hash,
                        });
                    }
                }
            }
        }
        match res.next_page_token {
            Some(tok) if !tok.is_empty() => page_token = Some(tok),
            _ => break,
        }
    }
    Ok(out)
}

fn normalize_phone_for_hash(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect()
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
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

    #[test]
    fn phone_normalization_strips_formatting() {
        assert_eq!(normalize_phone_for_hash("+1 (415) 555-0199"), "+14155550199");
        assert_eq!(normalize_phone_for_hash("0300-123 4567"), "03001234567");
    }
}
