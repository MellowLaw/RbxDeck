use std::{fs, io::ErrorKind, path::PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    error::{AppError, Result},
    roblox::games::{GameMetadata, game_page, invitation_code, private_invitation},
    storage::replace_file,
    vault::dpapi,
};

#[derive(Deserialize, Serialize)]
struct Game {
    id: Uuid,
    place_id: u64,
    name: String,
    cover_url: Option<String>,
    protected_invitation: Option<Vec<u8>>,
}

#[derive(Serialize)]
pub(crate) struct GameDto {
    id: Uuid,
    place_id: String,
    name: String,
    cover_url: Option<String>,
    private_server: bool,
}

#[cfg(test)]
impl GameDto {
    pub(crate) fn id_for_test(&self) -> Uuid {
        self.id
    }
}

impl Game {
    fn into_dto(self) -> GameDto {
        GameDto {
            id: self.id,
            place_id: self.place_id.to_string(),
            name: self.name,
            cover_url: self.cover_url,
            private_server: self.protected_invitation.is_some(),
        }
    }

    fn browser_destination(&self) -> Result<Zeroizing<String>> {
        match &self.protected_invitation {
            Some(bytes) => {
                let decrypted = dpapi::decrypt(bytes)?;
                let url =
                    std::str::from_utf8(&decrypted).map_err(|_| AppError::InvalidInvitation)?;
                private_invitation(url, self.place_id)
            }
            None => Ok(Zeroizing::new(game_page(self.place_id))),
        }
    }
}

#[derive(Clone)]
pub(crate) struct WatchTarget {
    id: Uuid,
    place_id: u64,
    pub name: String,
    protected_invitation: Option<Vec<u8>>,
}

impl WatchTarget {
    pub fn game_id(&self) -> Uuid {
        self.id
    }
}

/// Everything a native launch needs for one saved game.
pub(crate) struct LaunchTarget {
    pub place_id: u64,
    pub name: String,
    /// Normalized invitation URL, when the entry points at a private server.
    pub invitation: Option<Zeroizing<String>>,
    /// The link code inside that invitation.
    pub link_code: Option<Zeroizing<String>>,
}

#[derive(Deserialize, Serialize)]
struct Config {
    version: u8,
    games: Vec<Game>,
}

pub(crate) enum InvitationChange {
    Keep,
    Set(Zeroizing<String>),
    Clear,
}

pub(crate) struct GameLibrary(PathBuf);

impl GameLibrary {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    fn read(&self) -> Result<Config> {
        let bytes = match fs::read(&self.0) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Config {
                    version: 1,
                    games: Vec::new(),
                });
            }
            Err(_) => return Err(AppError::GameLibrary),
        };
        let config: Config = serde_json::from_slice(&bytes).map_err(|_| AppError::GameLibrary)?;
        if config.version != 1 {
            return Err(AppError::GameLibrary);
        }
        Ok(config)
    }

    fn save_config(&self, config: Config) -> Result<Vec<GameDto>> {
        let bytes = serde_json::to_vec_pretty(&config).map_err(|_| AppError::GameLibrary)?;
        replace_file(&self.0, &bytes).map_err(|_| AppError::GameLibrary)?;
        Ok(to_dtos(config))
    }

    pub fn list(&self) -> Result<Vec<GameDto>> {
        Ok(to_dtos(self.read()?))
    }

    pub fn save(
        &self,
        id: Option<Uuid>,
        place_id: u64,
        name: &str,
        metadata: GameMetadata,
        invitation: InvitationChange,
    ) -> Result<Vec<GameDto>> {
        let mut config = self.read()?;
        let index = id
            .map(|id| {
                config
                    .games
                    .iter()
                    .position(|game| game.id == id)
                    .ok_or(AppError::GameMissing)
            })
            .transpose()?;
        let previous = index.map(|index| &config.games[index]);
        let same_place = previous.filter(|game| game.place_id == place_id);
        let protected_invitation = match invitation {
            InvitationChange::Keep => Some(
                same_place
                    .and_then(|game| game.protected_invitation.clone())
                    .ok_or(AppError::InvalidInvitation)?,
            ),
            InvitationChange::Set(url) => Some(dpapi::encrypt(url.as_bytes())?.to_vec()),
            InvitationChange::Clear => None,
        };
        let name = if name.trim().is_empty() {
            metadata
                .name
                .or_else(|| same_place.map(|game| game.name.clone()))
                .unwrap_or_else(|| format!("Place {place_id}"))
        } else {
            name.trim().to_owned()
        };
        let game = Game {
            id: id.unwrap_or_else(Uuid::new_v4),
            place_id,
            name,
            cover_url: metadata
                .cover_url
                .or_else(|| same_place.and_then(|game| game.cover_url.clone())),
            protected_invitation,
        };
        if let Some(index) = index {
            config.games[index] = game;
        } else {
            config.games.push(game);
        }
        self.save_config(config)
    }

    pub fn missing_cover_places(&self) -> Result<Vec<(Uuid, u64)>> {
        Ok(self
            .read()?
            .games
            .into_iter()
            .filter(|game| game.cover_url.is_none())
            .map(|game| (game.id, game.place_id))
            .collect())
    }

    pub fn apply_metadata(&self, updates: Vec<(Uuid, GameMetadata)>) -> Result<Vec<GameDto>> {
        let mut config = self.read()?;
        let mut changed = false;
        for (id, metadata) in updates {
            if let Some(game) = config.games.iter_mut().find(|game| game.id == id) {
                if game.cover_url.is_none() && metadata.cover_url.is_some() {
                    game.cover_url = metadata.cover_url;
                    changed = true;
                }
                if game.name.starts_with("Place ")
                    && let Some(name) = metadata.name
                {
                    game.name = name;
                    changed = true;
                }
            }
        }
        if changed {
            self.save_config(config)
        } else {
            Ok(to_dtos(config))
        }
    }

    pub fn delete(&self, id: Uuid) -> Result<Vec<GameDto>> {
        let mut config = self.read()?;
        let previous_count = config.games.len();
        config.games.retain(|game| game.id != id);
        if config.games.len() == previous_count {
            return Ok(to_dtos(config));
        }
        self.save_config(config)
    }

    pub fn browser_destination(&self, id: Uuid) -> Result<Zeroizing<String>> {
        self.game(id)?.browser_destination()
    }

    pub fn launch_target(&self, id: Uuid) -> Result<LaunchTarget> {
        let game = self.game(id)?;
        self.build_launch_target(game)
    }

    pub fn watch_target(&self, id: Uuid) -> Result<WatchTarget> {
        let game = self.game(id)?;
        Ok(WatchTarget {
            id,
            place_id: game.place_id,
            name: game.name,
            protected_invitation: game.protected_invitation,
        })
    }

    pub fn watch_destination(&self, target: &WatchTarget) -> Result<Zeroizing<String>> {
        let game = self.validated_watch_game(target)?;
        game.browser_destination()
    }

    pub fn watch_launch_target(&self, target: &WatchTarget) -> Result<LaunchTarget> {
        let game = self.validated_watch_game(target)?;
        self.build_launch_target(game)
    }

    fn validated_watch_game(&self, target: &WatchTarget) -> Result<Game> {
        let game = self.game(target.id).map_err(|error| match error {
            AppError::GameMissing => AppError::WatchTargetChanged,
            error => error,
        })?;
        if game.place_id != target.place_id
            || game.protected_invitation != target.protected_invitation
        {
            return Err(AppError::WatchTargetChanged);
        }
        Ok(game)
    }

    fn build_launch_target(&self, game: Game) -> Result<LaunchTarget> {
        let invitation = match &game.protected_invitation {
            Some(bytes) => {
                let decrypted = dpapi::decrypt(bytes)?;
                let url =
                    std::str::from_utf8(&decrypted).map_err(|_| AppError::InvalidInvitation)?;
                Some(private_invitation(url, game.place_id)?)
            }
            None => None,
        };
        let link_code = invitation
            .as_ref()
            .and_then(|url| invitation_code(url.as_str()));
        Ok(LaunchTarget {
            place_id: game.place_id,
            name: game.name,
            invitation,
            link_code,
        })
    }

    fn game(&self, id: Uuid) -> Result<Game> {
        self.read()?
            .games
            .into_iter()
            .find(|game| game.id == id)
            .ok_or(AppError::GameMissing)
    }
}

fn to_dtos(config: Config) -> Vec<GameDto> {
    config.games.into_iter().map(Game::into_dto).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_persist_with_encrypted_invitations_and_sanitized_dtos() {
        let root = std::env::temp_dir().join(format!("rbxdeck-games-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let path = root.join("config.json");
        let link = "https://www.roblox.com/share?code=synthetic-invitation&type=Server";
        let library = GameLibrary::new(path.clone());
        let entries = library
            .save(
                None,
                1818,
                "Crossroads",
                GameMetadata::default(),
                InvitationChange::Set(private_invitation(link, 1818).unwrap()),
            )
            .unwrap();
        let id = entries[0].id;
        let reopened = GameLibrary::new(path.clone());
        assert!(reopened.list().unwrap()[0].private_server);
        assert_eq!(reopened.browser_destination(id).unwrap().as_str(), link);
        assert!(
            !fs::read_to_string(&path)
                .unwrap()
                .contains("synthetic-invitation")
        );
        let dto = serde_json::to_value(&entries[0]).unwrap();
        assert!(dto.get("protected_invitation").is_none());
        assert!(!dto.to_string().contains("synthetic-invitation"));
        assert!(matches!(
            reopened.save(
                Some(id),
                123,
                "",
                GameMetadata::default(),
                InvitationChange::Keep
            ),
            Err(AppError::InvalidInvitation)
        ));
        let updated = reopened
            .save(
                Some(id),
                1818,
                "Renamed",
                GameMetadata::default(),
                InvitationChange::Keep,
            )
            .unwrap();
        assert_eq!(updated[0].name, "Renamed");
        assert_eq!(reopened.browser_destination(id).unwrap().as_str(), link);
        reopened
            .save(
                Some(id),
                123,
                "",
                GameMetadata::default(),
                InvitationChange::Clear,
            )
            .unwrap();
        assert_eq!(
            reopened.browser_destination(id).unwrap().as_str(),
            "https://www.roblox.com/games/123"
        );
        assert!(reopened.delete(id).unwrap().is_empty());
        assert!(matches!(
            reopened.browser_destination(id),
            Err(AppError::GameMissing)
        ));
        fs::remove_dir_all(root).unwrap();
    }
}
