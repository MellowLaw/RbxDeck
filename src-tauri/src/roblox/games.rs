use reqwest::{StatusCode, header::LOCATION};
use serde::Deserialize;
use url::Url;
use zeroize::Zeroizing;

use super::client::{RobloxClient, is_allowed, is_allowed_image_url};
use crate::error::{AppError, Result};

pub(crate) const ROBLOX_SITE: &str = "https://www.roblox.com";

pub(crate) fn parse_place(input: &str) -> Result<u64> {
    let input = input.trim();
    if let Some(id) = positive_id(input) {
        return Ok(id);
    }
    let url = Url::parse(input).map_err(|_| AppError::InvalidPlace)?;
    place_from_url(&url).ok_or(AppError::InvalidPlace)
}

fn positive_id(text: &str) -> Option<u64> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok().filter(|id| *id > 0)
}

fn roblox_website(url: &Url) -> bool {
    is_allowed(url) && url.host_str() == Some("www.roblox.com")
}

fn place_from_url(url: &Url) -> Option<u64> {
    if !roblox_website(url) {
        return None;
    }
    let mut parts = url.path_segments()?;
    if parts.next()? != "games" {
        return None;
    }
    positive_id(parts.next()?)
}

pub(crate) fn game_page(place_id: u64) -> String {
    format!("{ROBLOX_SITE}/games/{place_id}")
}

pub(crate) fn private_invitation(input: &str, place_id: u64) -> Result<Zeroizing<String>> {
    let url = Url::parse(input.trim()).map_err(|_| AppError::InvalidInvitation)?;
    if !roblox_website(&url) {
        return Err(AppError::InvalidInvitation);
    }
    if url.path().trim_end_matches('/') == "/share" {
        let kind = query_value(&url, "type").ok_or(AppError::InvalidInvitation)?;
        let code = query_value(&url, "code").ok_or(AppError::InvalidInvitation)?;
        if kind.eq_ignore_ascii_case("Server") && valid_invitation_code(&code) {
            return Ok(Zeroizing::new(format!(
                "{ROBLOX_SITE}/share?code={}&type=Server",
                code.as_str()
            )));
        }
    } else if place_from_url(&url) == Some(place_id) {
        let code = query_value(&url, "privateServerLinkCode").ok_or(AppError::InvalidInvitation)?;
        if valid_invitation_code(&code) {
            return Ok(Zeroizing::new(format!(
                "{}?privateServerLinkCode={}",
                game_page(place_id),
                code.as_str()
            )));
        }
    }
    Err(AppError::InvalidInvitation)
}

fn query_value(url: &Url, name: &str) -> Option<Zeroizing<String>> {
    let mut matches = url.query_pairs().filter(|(key, _)| key == name);
    let (_, value) = matches.next()?;
    let value = Zeroizing::new(value.into_owned());
    matches.next().is_none().then_some(value)
}

fn valid_invitation_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 128
        && code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// The link code inside a normalized invitation URL.
pub(crate) fn invitation_code(invitation: &str) -> Option<Zeroizing<String>> {
    let url = Url::parse(invitation.trim()).ok()?;
    if !roblox_website(&url) {
        return None;
    }
    let name = if url.path().trim_end_matches('/') == "/share" {
        "code"
    } else {
        "privateServerLinkCode"
    };
    query_value(&url, name).filter(|code| valid_invitation_code(code))
}

#[derive(Default)]
pub(crate) struct GameMetadata {
    pub name: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Deserialize)]
struct Reply<T> {
    data: Vec<T>,
}

#[derive(Deserialize)]
struct Experience {
    id: u64,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Covers {
    universe_id: u64,
    thumbnails: Vec<Cover>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cover {
    state: String,
    image_url: Option<String>,
}

impl RobloxClient {
    pub async fn game_metadata(&self, place_id: u64) -> GameMetadata {
        let Some(universe_id) = self.game_universe(place_id).await else {
            return GameMetadata::default();
        };
        GameMetadata {
            name: self.game_name(universe_id).await,
            cover_url: self.game_cover(universe_id).await,
        }
    }

    async fn game_universe(&self, place_id: u64) -> Option<u64> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct UniverseReply {
            universe_id: Option<u64>,
        }
        if let Ok(api_url) =
            Url::parse(&format!("https://apis.roblox.com/universes/v1/places/{place_id}/universe"))
            && let Ok(req) = self.get(api_url)
            && let Ok(resp) = req.send().await
            && resp.status() == StatusCode::OK
            && let Ok(reply) = resp.json::<UniverseReply>().await
            && let Some(id) = reply.universe_id.filter(|id| *id > 0)
        {
            return Some(id);
        }
        let page = Url::parse(&game_page(place_id)).ok()?;
        let mut response = self.get(page.clone()).ok()?.send().await.ok()?;
        if response.status().is_redirection() {
            let path = response.headers().get(LOCATION)?.to_str().ok()?;
            let redirected = page.join(path).ok()?;
            if place_from_url(&redirected) != Some(place_id) || redirected.query().is_some() {
                return None;
            }
            response = self.get(redirected).ok()?.send().await.ok()?;
        }
        if response.status() != StatusCode::OK {
            return None;
        }
        universe_from_page(&response.text().await.ok()?, place_id)
    }

    async fn game_name(&self, universe_id: u64) -> Option<String> {
        let mut url = Url::parse("https://games.roblox.com/v1/games").ok()?;
        url.query_pairs_mut()
            .append_pair("universeIds", &universe_id.to_string());
        let reply: Reply<Experience> = self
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
        reply
            .data
            .into_iter()
            .find(|experience| experience.id == universe_id)
            .map(|experience| experience.name)
            .filter(|name| !name.trim().is_empty())
    }

    async fn game_cover(&self, universe_id: u64) -> Option<String> {
        let mut url =
            Url::parse("https://thumbnails.roblox.com/v1/games/multiget/thumbnails").ok()?;
        url.query_pairs_mut()
            .append_pair("universeIds", &universe_id.to_string())
            .append_pair("countPerUniverse", "1")
            .append_pair("size", "576x324")
            .append_pair("format", "Png")
            .append_pair("isCircular", "false");
        let reply: Reply<Covers> = self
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
        let cover = reply
            .data
            .into_iter()
            .find(|entry| entry.universe_id == universe_id)?
            .thumbnails
            .into_iter()
            .find(|cover| cover.state == "Completed")?;
        let url = Url::parse(&cover.image_url?).ok()?;
        is_allowed_image_url(&url).then(|| url.to_string())
    }
}

fn universe_from_page(html: &str, place_id: u64) -> Option<u64> {
    fn attribute_id(tag: &str, attribute: &str) -> Option<u64> {
        let (_, value) = tag.split_once(attribute)?;
        positive_id(value.split_once('"')?.0)
    }
    let (before, after) = html.split_once(r#"id="game-detail-meta-data""#)?;
    let tag_start = before.rsplit_once('<')?.1;
    let tag_end = after.split_once('>')?.0;
    let tag = format!("{tag_start} {tag_end}");
    if attribute_id(&tag, "data-place-id=\"") != Some(place_id) {
        return None;
    }
    attribute_id(&tag, "data-universe-id=\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_ids_and_links_are_strictly_validated() {
        assert_eq!(parse_place(" 1818 ").unwrap(), 1818);
        assert_eq!(
            parse_place("https://www.roblox.com/games/1818/Crossroads").unwrap(),
            1818
        );
        for bad in [
            "0",
            "+1818",
            "18446744073709551616",
            "http://www.roblox.com/games/1818",
            "https://www.roblox.com.evil.example/games/1818",
            "https://www.roblox.com:444/games/1818",
            "https://www.roblox.com/users/1818",
        ] {
            assert!(parse_place(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn private_invitations_validate_and_drop_unrelated_query_fields() {
        let share = private_invitation(
            "https://www.roblox.com/share?code=test-invite&type=Server&redirect=example",
            1818,
        )
        .unwrap();
        assert_eq!(
            share.as_str(),
            "https://www.roblox.com/share?code=test-invite&type=Server"
        );
        let legacy = private_invitation(
            "https://www.roblox.com/games/1818/Crossroads?privateServerLinkCode=test-invite",
            1818,
        )
        .unwrap();
        assert_eq!(
            legacy.as_str(),
            "https://www.roblox.com/games/1818?privateServerLinkCode=test-invite"
        );
        for bad in [
            "https://www.roblox.com/games/123?privateServerLinkCode=test-invite",
            "https://www.roblox.com/share?code=test&type=Experience",
            "https://www.roblox.com/share?code=test%26type%3DServer&type=Server",
            "https://www.roblox.com/share?code=a&code=b&type=Server",
            "https://www.roblox.com.evil.example/share?code=test&type=Server",
        ] {
            assert!(private_invitation(bad, 1818).is_err(), "{bad}");
        }
    }

    #[test]
    fn game_page_mapping_must_match_the_requested_place() {
        let html = r#"<div data-place-id="1818" id="game-detail-meta-data" data-universe-id="13058"></div>"#;
        assert_eq!(universe_from_page(html, 1818), Some(13058));
        assert_eq!(universe_from_page(html, 1234), None);
        assert_eq!(
            universe_from_page(r#"<div data-universe-id="13058">"#, 1818),
            None
        );
    }
}
