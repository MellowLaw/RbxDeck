use std::time::Duration;

use reqwest::{
    Client, StatusCode,
    header::{CONTENT_TYPE, COOKIE, HeaderValue, REFERER},
    redirect::Policy,
};
use serde::Deserialize;
use url::Url;
use zeroize::Zeroizing;

use crate::error::{AppError, Result};

pub(crate) const LOGIN_URL: &str = "https://www.roblox.com/login";
pub(crate) const COOKIE_NAME: &str = ".ROBLOSECURITY";
const OWNERSHIP_URL: &str = "https://users.roblox.com/v1/users/authenticated";
const HEADSHOT_URL: &str = "https://thumbnails.roblox.com/v1/users/avatar-headshot";
const TICKET_URL: &str = "https://auth.roblox.com/v1/authentication-ticket/";
const CSRF_HEADER: &str = "x-csrf-token";
const TICKET_HEADER: &str = "rbx-authentication-ticket";
/// Roblox only computes a fresh ticket when the caller asks for the negotiated
/// flow; without it the endpoint answers without the ticket header.
const NEGOTIATION_HEADER: &str = "RBXAuthenticationNegotiation";
const MAX_TICKET_LEN: usize = 4096;
const HOSTS: [&str; 7] = [
    "auth.roblox.com",
    "users.roblox.com",
    "games.roblox.com",
    "thumbnails.roblox.com",
    "presence.roblox.com",
    "www.roblox.com",
    "apis.roblox.com",
];

const IMAGE_HOSTS: [&str; 2] = ["thumbnails.roblox.com", "tr.rbxcdn.com"];

pub(crate) fn is_allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && url.host_str().is_some_and(|host| HOSTS.contains(&host))
}

pub(super) fn is_allowed_image_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && url
            .host_str()
            .is_some_and(|host| IMAGE_HOSTS.contains(&host))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RobloxUser {
    pub id: u64,
    pub name: String,
    pub display_name: String,
}

#[derive(Deserialize)]
struct Headshots {
    data: Vec<Headshot>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Headshot {
    target_id: u64,
    state: String,
    image_url: Option<String>,
}

#[derive(Clone)]
pub(crate) struct RobloxClient(Client);

impl RobloxClient {
    pub fn new() -> Result<Self> {
        Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(Policy::none())
            .user_agent(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(12))
            .build()
            .map(Self)
            .map_err(|_| AppError::RobloxUnavailable)
    }

    pub(super) fn get(&self, url: Url) -> Result<reqwest::RequestBuilder> {
        if !is_allowed(&url) {
            return Err(AppError::BlockedUrl);
        }
        Ok(self.0.get(url))
    }

    pub(super) fn post(&self, url: Url) -> Result<reqwest::RequestBuilder> {
        if !is_allowed(&url) {
            return Err(AppError::BlockedUrl);
        }
        Ok(self.0.post(url))
    }

    /// `RBX-Authentication-Ticket` for a single `roblox-player:` launch.
    ///
    /// The ticket is a bearer credential: it stays in `Zeroizing<String>` and is
    /// never returned across IPC or written to a log.
    pub async fn authentication_ticket(
        &self,
        cookie: &Zeroizing<String>,
        place_id: u64,
    ) -> Result<Zeroizing<String>> {
        let url = Url::parse(TICKET_URL).map_err(|_| AppError::BlockedUrl)?;
        let referer = HeaderValue::from_str(&format!("https://www.roblox.com/games/{place_id}"))
            .map_err(|_| AppError::TicketUnavailable)?;
        let cookie = cookie_header(cookie)?;
        let mut csrf: Option<Zeroizing<String>> = None;

        for attempt in 0..3 {
            let mut request = self
                .post(url.clone())?
                .header(COOKIE, cookie.clone())
                .header(REFERER, referer.clone())
                .header(NEGOTIATION_HEADER, "1")
                .header(CONTENT_TYPE, "application/json")
                .body("");
            if let Some(token) = &csrf {
                let value =
                    HeaderValue::from_str(token.as_str()).map_err(|_| AppError::TicketUnavailable)?;
                request = request.header(CSRF_HEADER, value);
            }
            let response = request
                .send()
                .await
                .map_err(|_| AppError::RobloxUnavailable)?;

            // Roblox ships the ticket in a response header; read it before the
            // status so a non-200 that still carries one is not thrown away.
            if let Some(ticket) = sensitive_header(&response, TICKET_HEADER).filter(valid_ticket) {
                return Ok(ticket);
            }

            match response.status() {
                StatusCode::FORBIDDEN => {
                    // The first 403 hands back the CSRF token that must be
                    // echoed; a repeated 403 means the request itself was
                    // refused (dead session, security check, restricted account).
                    match sensitive_header(&response, CSRF_HEADER) {
                        Some(token) if attempt < 2 && csrf.as_ref() != Some(&token) => {
                            csrf = Some(token);
                        }
                        Some(_) => return Err(AppError::TicketUnavailable),
                        None => return Err(AppError::Expired),
                    }
                }
                StatusCode::TOO_MANY_REQUESTS if attempt < 2 => {
                    tokio::time::sleep(retry_after(&response)).await;
                }
                StatusCode::UNAUTHORIZED => return Err(AppError::Expired),
                StatusCode::TOO_MANY_REQUESTS => return Err(AppError::RateLimited),
                _ => return Err(AppError::RobloxUnavailable),
            }
        }
        Err(AppError::TicketUnavailable)
    }

    pub async fn authenticated_user(&self, cookie: &Zeroizing<String>) -> Result<RobloxUser> {
        let header = cookie_header(cookie)?;
        let url = Url::parse(OWNERSHIP_URL).map_err(|_| AppError::BlockedUrl)?;
        let response = self
            .get(url)?
            .header(COOKIE, header)
            .send()
            .await
            .map_err(|_| AppError::RobloxUnavailable)?;

        match response.status() {
            StatusCode::OK => response
                .json()
                .await
                .map_err(|_| AppError::RobloxUnavailable),
            StatusCode::UNAUTHORIZED => Err(AppError::Expired),
            _ => Err(AppError::RobloxUnavailable),
        }
    }

    pub async fn avatar_headshot(&self, user_id: u64) -> Option<String> {
        let mut url = Url::parse(HEADSHOT_URL).ok()?;
        url.query_pairs_mut()
            .append_pair("userIds", &user_id.to_string())
            .append_pair("size", "150x150")
            .append_pair("format", "Png")
            .append_pair("isCircular", "false");
        let response = self.get(url).ok()?.send().await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        let result: Headshots = response.json().await.ok()?;
        let image_url = result
            .data
            .into_iter()
            .find(|image| image.target_id == user_id && image.state == "Completed")?
            .image_url?;
        let url = Url::parse(&image_url).ok()?;
        is_allowed_image_url(&url).then(|| url.to_string())
    }
}

/// `Cookie: .ROBLOSECURITY=<value>` marked sensitive so `reqwest` debug output
/// cannot echo it.
pub(super) fn cookie_header(cookie: &Zeroizing<String>) -> Result<HeaderValue> {
    if cookie.is_empty() || cookie.bytes().any(|byte| matches!(byte, b';' | b',')) {
        return Err(AppError::Expired);
    }
    let value = Zeroizing::new(format!("{COOKIE_NAME}={}", cookie.as_str()));
    let mut header = HeaderValue::from_str(&value).map_err(|_| AppError::Expired)?;
    header.set_sensitive(true);
    drop(value);
    Ok(header)
}

fn sensitive_header(response: &reqwest::Response, name: &str) -> Option<Zeroizing<String>> {
    let value = response.headers().get(name)?.to_str().ok()?;
    (!value.is_empty()).then(|| Zeroizing::new(value.to_owned()))
}

fn valid_ticket(ticket: &Zeroizing<String>) -> bool {
    !ticket.is_empty()
        && ticket.len() <= MAX_TICKET_LEN
        && ticket.bytes().all(|byte| (0x21..=0x7E).contains(&byte))
}

fn retry_after(response: &reqwest::Response) -> Duration {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|seconds| Duration::from_secs(seconds.clamp(1, 15)))
        .unwrap_or(Duration::from_secs(3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_exact_official_https_hosts() {
        let client = RobloxClient::new().unwrap();
        for host in HOSTS {
            let url = Url::parse(&format!("https://{host}/")).unwrap();
            assert!(client.get(url).is_ok(), "{host}");
        }
        for url in [
            "http://auth.roblox.com/",
            "ftp://games.roblox.com/",
            "https://roblox.com/",
            "https://evil.com/",
            "https://roblox.com.evil.com/",
            "https://users.roblox.com.evil.com/",
            "https://spoof.users.roblox.com/",
            "https://users.roblox.com./",
            "https://users.roblox.com@evil.com/",
            "https://other@users.roblox.com/",
            "https://users.roblox.com:8443/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://tr.rbxcdn.com/",
            "//users.roblox.com/",
        ] {
            assert!(
                matches!(
                    Url::parse(url)
                        .map_err(|_| AppError::BlockedUrl)
                        .and_then(|url| client.get(url)),
                    Err(AppError::BlockedUrl)
                ),
                "{url}"
            );
        }
    }
}
