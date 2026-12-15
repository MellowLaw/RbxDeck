//! Builds the `roblox-player:` launch URI for one saved account.
//!
//! The ticket comes from [`RobloxClient::authentication_ticket`] and lives only
//! long enough to be placed in the URI handed to the registered Roblox protocol
//! handler. Everything here stays inside the Rust process: no ticket, access
//! code, or launch URI crosses the Tauri IPC boundary.

use std::{
    fmt::Write as _,
    time::{SystemTime, UNIX_EPOCH},
};

use reqwest::{
    StatusCode,
    header::{COOKIE, LOCATION},
};
use serde::Deserialize;
use url::{Url, form_urlencoded};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::client::{RobloxClient, cookie_header, is_allowed};
use crate::error::{AppError, Result};

const PLACE_LAUNCHER: &str = "https://assetgame.roblox.com/game/PlaceLauncher.ashx";
const PUBLIC_SERVERS: &str = "https://games.roblox.com/v1/games";
const ROBLOX_SITE_HOST: &str = "www.roblox.com";

/// Link code from the saved invitation plus the access code Roblox resolves it to.
pub(crate) struct PrivateTarget {
    pub link_code: Zeroizing<String>,
    pub access_code: Zeroizing<String>,
}

/// A browser tracker id groups one launch. Roblox expects a decimal number.
pub(crate) fn browser_tracker_id() -> String {
    let bytes = Uuid::new_v4().into_bytes();
    let mut value = 0u64;
    for byte in &bytes[..8] {
        value = (value << 8) | u64::from(*byte);
    }
    format!("{:013}", value % 10_000_000_000_000)
}

/// Resolves a saved invitation URL into the access code the place launcher needs.
///
/// `/share?code=…` redirects to the experience page, whose HTML carries
/// `Roblox.GameLauncher.joinPrivateGame(<placeId>, '<accessCode>')`.
pub(crate) async fn access_code(
    client: &RobloxClient,
    cookie: &Zeroizing<String>,
    invitation: &Zeroizing<String>,
    place_id: u64,
) -> Result<Zeroizing<String>> {
    let header = cookie_header(cookie)?;
    let mut url = Url::parse(invitation.as_str()).map_err(|_| AppError::InvalidInvitation)?;
    for _ in 0..4 {
        if !is_allowed(&url) || url.host_str() != Some(ROBLOX_SITE_HOST) {
            return Err(AppError::PrivateInvitationHost);
        }
        let response = client
            .get(url.clone())?
            .header(COOKIE, header.clone())
            .send()
            .await
            .map_err(|_| AppError::RobloxUnavailable)?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or(AppError::PrivateServerUnavailable)?;
            url = url
                .join(location)
                .map_err(|_| AppError::PrivateServerUnavailable)?;
            continue;
        }
        if response.status() != StatusCode::OK {
            return Err(AppError::PrivateServerUnavailable);
        }
        let html = response
            .text()
            .await
            .map_err(|_| AppError::RobloxUnavailable)?;
        return code_from_page(&html, place_id).ok_or(AppError::PrivateServerUnavailable);
    }
    Err(AppError::PrivateServerUnavailable)
}

fn code_from_page(html: &str, place_id: u64) -> Option<Zeroizing<String>> {
    let marker = "joinPrivateGame(";
    let mut rest = html;
    while let Some(index) = rest.find(marker) {
        rest = &rest[index + marker.len()..];
        if let Some(code) = join_arguments(rest, place_id) {
            return Some(code);
        }
    }
    // Some page variants only embed the code in serialized state.
    let shapes: [(&str, char); 4] = [
        ("\"accessCode\":\"", '"'),
        ("\\\"accessCode\\\":\\\"", '\\'),
        ("accessCode=\"", '"'),
        ("accessCode='", '\''),
    ];
    for (marker, stop) in shapes {
        let Some(index) = html.find(marker) else {
            continue;
        };
        let tail = &html[index + marker.len()..];
        let Some(end) = tail.find(stop) else {
            continue;
        };
        if valid_phrase(&tail[..end]) {
            return Some(Zeroizing::new(tail[..end].to_owned()));
        }
    }
    None
}

fn join_arguments(text: &str, place_id: u64) -> Option<Zeroizing<String>> {
    let text = text.trim_start();
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    if digits.parse::<u64>().ok() != Some(place_id) {
        return None;
    }
    let rest = text[digits.len()..].trim_start().strip_prefix(',')?;
    let rest = rest.trim_start();
    let quote = rest.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest = &rest[quote.len_utf8()..];
    let end = rest.find(quote)?;
    valid_phrase(&rest[..end]).then(|| Zeroizing::new(rest[..end].to_owned()))
}

/// Picks one public server with room for every account so they join together.
/// Returns `None` when no server has enough free slots.
pub(crate) async fn public_server_job(
    client: &RobloxClient,
    place_id: u64,
    slots: usize,
) -> Option<String> {
    let mut url = Url::parse(&format!("{PUBLIC_SERVERS}/{place_id}/servers/Public")).ok()?;
    url.query_pairs_mut()
        .append_pair("sortOrder", "Asc")
        .append_pair("limit", "100");
    let reply: ServerList = client
        .get(url)
        .ok()?
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let slots = u32::try_from(slots).unwrap_or(u32::MAX).max(1);
    reply
        .data
        .into_iter()
        .find(|server| {
            server.playing > 0
                && server.playing < server.max_players
                && server.max_players - server.playing >= slots
                && valid_job_id(&server.id)
        })
        .map(|server| server.id)
}

#[derive(Deserialize)]
struct ServerList {
    data: Vec<Server>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Server {
    id: String,
    playing: u32,
    max_players: u32,
}

/// Assembles the URI the Windows `roblox-player` handler consumes.
pub(crate) fn launch_uri(
    ticket: &Zeroizing<String>,
    place_id: u64,
    tracker_id: &str,
    job_id: Option<&str>,
    private: Option<&PrivateTarget>,
) -> Result<Zeroizing<String>> {
    if ticket.is_empty() || place_id == 0 || !valid_tracker_id(tracker_id) {
        return Err(AppError::TicketUnavailable);
    }
    let mut launcher = format!("{PLACE_LAUNCHER}?");
    match (private, job_id) {
        (Some(target), _) => {
            if !valid_phrase(&target.link_code) || !valid_phrase(&target.access_code) {
                return Err(AppError::InvalidInvitation);
            }
            // Both codes are percent-encoded: they can legitimately contain
            // `+`, `=` or `/`, and the place launcher URL is itself encoded
            // once more below.
            let access: String =
                form_urlencoded::byte_serialize(target.access_code.as_bytes()).collect();
            let link: String =
                form_urlencoded::byte_serialize(target.link_code.as_bytes()).collect();
            write!(
                launcher,
                "request=RequestPrivateGame&placeId={place_id}&accessCode={access}&linkCode={link}",
            )
            .map_err(|_| AppError::LaunchUnavailable)?;
        }
        (None, Some(job)) => {
            if !valid_job_id(job) {
                return Err(AppError::LaunchUnavailable);
            }
            write!(
                launcher,
                "request=RequestGameJob&browserTrackerId={tracker_id}&placeId={place_id}&gameId={job}&isPlayTogetherGame=false",
            )
            .map_err(|_| AppError::LaunchUnavailable)?;
        }
        (None, None) => {
            write!(
                launcher,
                "request=RequestGame&browserTrackerId={tracker_id}&placeId={place_id}&isPlayTogetherGame=false",
            )
            .map_err(|_| AppError::LaunchUnavailable)?;
        }
    }
    let encoded: String = form_urlencoded::byte_serialize(launcher.as_bytes()).collect();
    let launch_time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    Ok(Zeroizing::new(format!(
        "roblox-player:1+launchmode:play+gameinfo:{}+launchtime:{launch_time}+placelauncherurl:{encoded}+browsertrackerid:{tracker_id}+robloxLocale:en_us+gameLocale:en_us+channel:+LaunchExp:InApp",
        ticket.as_str(),
    )))
}

fn valid_tracker_id(tracker: &str) -> bool {
    !tracker.is_empty() && tracker.len() <= 20 && tracker.bytes().all(|byte| byte.is_ascii_digit())
}

fn valid_job_id(job: &str) -> bool {
    !job.is_empty()
        && job.len() <= 64
        && job
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Invitation and access codes are printable ASCII without whitespace. They are
/// percent-encoded into the place launcher URL, so the only real requirement is
/// that no control character or space sneaks in.
fn valid_phrase(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text.bytes().all(|byte| (0x21..=0x7E).contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_invitation_rejects_an_unapproved_destination_before_sending() {
        let client = RobloxClient::new().unwrap();
        let cookie = Zeroizing::new("synthetic-cookie".to_owned());
        for destination in [
            "https://www.roblox.com.example.com/share",
            "https://games.roblox.com/share",
            "http://www.roblox.com/share",
        ] {
            let invitation = Zeroizing::new(destination.to_owned());
            assert!(matches!(
                tauri::async_runtime::block_on(access_code(&client, &cookie, &invitation, 1818)),
                Err(AppError::PrivateInvitationHost)
            ));
        }
    }

    #[test]
    fn access_codes_are_read_only_for_the_requested_place() {
        let html = r#"<script>Roblox.GameLauncher.joinPrivateGame(1818, 'a1b2-c3d4');</script>"#;
        assert_eq!(code_from_page(html, 1818).unwrap().as_str(), "a1b2-c3d4");
        assert!(code_from_page(html, 1234).is_none());

        let spaced = r#"Roblox.GameLauncher.joinPrivateGame( 1818 , "e5f6" )"#;
        assert_eq!(code_from_page(spaced, 1818).unwrap().as_str(), "e5f6");
        assert!(
            code_from_page(r#"joinPrivateGame(1818, 'bad code')"#, 1818).is_none(),
            "codes outside the token alphabet are rejected"
        );
        assert!(code_from_page("<html></html>", 1818).is_none());
        assert_eq!(
            code_from_page(r#"{"accessCode":"json-code"}"#, 1818)
                .unwrap()
                .as_str(),
            "json-code"
        );
    }

    #[test]
    fn public_launch_uris_encode_the_place_launcher_url() {
        let ticket = Zeroizing::new("synthetic-ticket".to_string());
        let uri = launch_uri(&ticket, 1818, "1234567890123", None, None).unwrap();
        assert!(uri.starts_with("roblox-player:1+launchmode:play+gameinfo:synthetic-ticket+"));
        assert!(uri.contains("+browsertrackerid:1234567890123"));
        assert!(uri.contains("placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2F"));
        assert!(uri.contains("request%3DRequestGame"));
        assert!(uri.contains("placeId%3D1818"));
        assert!(uri.ends_with("+channel:+LaunchExp:InApp"));
    }

    #[test]
    fn job_and_private_targets_reach_the_place_launcher() {
        let ticket = Zeroizing::new("synthetic-ticket".to_string());
        let job = launch_uri(&ticket, 1818, "42", Some("2f4a1c8e-0000-4000-8000-000000000001"), None)
            .unwrap();
        assert!(job.contains("request%3DRequestGameJob"));
        assert!(job.contains("gameId%3D2f4a1c8e-0000-4000-8000-000000000001"));

        let private = PrivateTarget {
            link_code: Zeroizing::new("link-code".to_string()),
            access_code: Zeroizing::new("access-code".to_string()),
        };
        let uri = launch_uri(&ticket, 1818, "42", None, Some(&private)).unwrap();
        assert!(uri.contains("request%3DRequestPrivateGame"));
        assert!(uri.contains("accessCode%3Daccess-code"));
        assert!(uri.contains("linkCode%3Dlink-code"));
    }

    #[test]
    fn invalid_inputs_are_refused_before_any_launch() {
        let ticket = Zeroizing::new("synthetic-ticket".to_string());
        assert!(matches!(
            launch_uri(&ticket, 1818, "not-a-number", None, None),
            Err(AppError::TicketUnavailable)
        ));
        assert!(matches!(
            launch_uri(&ticket, 1818, "42", Some("bad job&id"), None),
            Err(AppError::LaunchUnavailable)
        ));
        let bad = PrivateTarget {
            link_code: Zeroizing::new("bad code".to_string()),
            access_code: Zeroizing::new("ok".to_string()),
        };
        assert!(matches!(
            launch_uri(&ticket, 1818, "42", None, Some(&bad)),
            Err(AppError::InvalidInvitation)
        ));
        assert!(launch_uri(&Zeroizing::new(String::new()), 1818, "42", None, None).is_err());
    }

    #[test]
    fn private_codes_are_percent_encoded_into_the_launcher_url() {
        let ticket = Zeroizing::new("synthetic-ticket".to_string());
        let target = PrivateTarget {
            link_code: Zeroizing::new("a+b/c=".to_string()),
            access_code: Zeroizing::new("x+y/z=".to_string()),
        };
        let uri = launch_uri(&ticket, 1818, "42", None, Some(&target)).unwrap();
        // The inner query is encoded once, then the whole launcher URL again.
        assert!(!uri.contains("a+b"));
        assert!(uri.contains("accessCode%3Dx%252By%252Fz%253D"));
        assert!(uri.contains("linkCode%3Da%252Bb%252Fc%253D"));
    }

    #[test]
    fn tracker_ids_are_decimal_and_bounded() {
        let tracker = browser_tracker_id();
        assert_eq!(tracker.len(), 13);
        assert!(tracker.bytes().all(|byte| byte.is_ascii_digit()));
        assert!(!valid_tracker_id(""));
        assert!(!valid_tracker_id("12a"));
    }
}
