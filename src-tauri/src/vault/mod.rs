pub(crate) mod dpapi;
pub(crate) mod login_webview;

use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    error::{AppError, Result},
    roblox::client::{RobloxClient, RobloxUser},
    storage::replace_file,
    win32::utc_now,
};

const VAULT_VERSION: u8 = 1;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CookieHealth {
    Valid,
    Expired,
    Unavailable,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct AccountDto {
    pub(crate) id: Uuid,
    pub(crate) user_id: u64,
    pub(crate) username: String,
    pub(crate) display_name: String,
    pub(crate) avatar_url: Option<String>,
    pub(crate) groups: Vec<String>,
    pub(crate) added_at: String,
    pub(crate) last_verified: Option<String>,
    pub(crate) health: CookieHealth,
}

#[derive(Serialize, Deserialize)]
struct Account {
    #[serde(flatten)]
    profile: AccountDto,
    cookie: Zeroizing<String>,
}

#[derive(Serialize, Deserialize)]
struct VaultData {
    version: u8,
    accounts: Vec<Account>,
}

impl VaultData {
    fn into_profiles(self) -> Vec<AccountDto> {
        self.accounts
            .into_iter()
            .map(|account| account.profile)
            .collect()
    }
}

pub(crate) struct Vault {
    path: PathBuf,
    _instance_lock: File,
}

impl Vault {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(&root).map_err(|_| AppError::Storage)?;
        // Keep other RbxDeck processes from writing the same vault or sweeping its login profile.
        let instance_lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join("instance.lock"))
            .map_err(|_| AppError::InstanceLock)?;
        Ok(Self {
            path: root.join("vault.bin"),
            _instance_lock: instance_lock,
        })
    }

    fn read(&self) -> Result<VaultData> {
        let encrypted = match fs::read(&self.path) {
            Ok(data) => data,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(VaultData {
                    version: VAULT_VERSION,
                    accounts: Vec::new(),
                });
            }
            Err(_) => return Err(AppError::Storage),
        };
        let plaintext = dpapi::decrypt(&encrypted)?;
        let data: VaultData =
            serde_json::from_slice(&plaintext).map_err(|_| AppError::InvalidVault)?;
        if data.version != VAULT_VERSION {
            return Err(AppError::InvalidVault);
        }
        Ok(data)
    }

    fn save(&self, data: &VaultData) -> Result<()> {
        let mut plaintext = Zeroizing::new(Vec::new());
        serde_json::to_writer(&mut *plaintext, data).map_err(|_| AppError::Storage)?;
        let encrypted = dpapi::encrypt(&plaintext)?;
        drop(plaintext);
        replace_file(&self.path, &encrypted).map_err(|_| AppError::Storage)
    }

    pub fn list(&self) -> Result<Vec<AccountDto>> {
        Ok(self.read()?.into_profiles())
    }

    /// The session cookie for a launch. The caller must keep it in
    /// `Zeroizing<String>` and drop it as soon as the ticket is issued.
    pub fn launch_material(&self, id: Uuid) -> Result<(String, Zeroizing<String>)> {
        let data = self.read()?;
        let account = data
            .accounts
            .iter()
            .find(|account| account.profile.id == id)
            .ok_or(AppError::AccountMissing)?;
        if account.cookie.is_empty() {
            return Err(AppError::Expired);
        }
        Ok((account.profile.username.clone(), account.cookie.clone()))
    }

    pub fn add(
        &self,
        user: RobloxUser,
        cookie: Zeroizing<String>,
        avatar_url: Option<String>,
    ) -> Result<Vec<AccountDto>> {
        let mut data = self.read()?;
        let now = utc_now();
        if let Some(account) = data
            .accounts
            .iter_mut()
            .find(|account| account.profile.user_id == user.id)
        {
            account.cookie = cookie;
            account.profile.username = user.name;
            account.profile.display_name = user.display_name;
            account.profile.avatar_url = avatar_url;
            account.profile.last_verified = Some(now);
            account.profile.health = CookieHealth::Valid;
        } else {
            data.accounts.push(Account {
                profile: AccountDto {
                    id: Uuid::new_v4(),
                    user_id: user.id,
                    username: user.name,
                    display_name: user.display_name,
                    avatar_url,
                    groups: Vec::new(),
                    added_at: now.clone(),
                    last_verified: Some(now),
                    health: CookieHealth::Valid,
                },
                cookie,
            });
        }
        self.save(&data)?;
        Ok(data.into_profiles())
    }

    pub async fn verify_all(&self, client: &RobloxClient) -> Result<Vec<AccountDto>> {
        let mut data = self.read()?;
        if data.accounts.is_empty() {
            return Ok(Vec::new());
        }
        for account in &mut data.accounts {
            account.profile.health = match client.authenticated_user(&account.cookie).await {
                Ok(user) if user.id == account.profile.user_id => {
                    account.profile.username = user.name;
                    account.profile.display_name = user.display_name;
                    if let Some(avatar_url) = client.avatar_headshot(user.id).await {
                        account.profile.avatar_url = Some(avatar_url);
                    }
                    CookieHealth::Valid
                }
                Ok(_) | Err(AppError::Expired) => CookieHealth::Expired,
                Err(_) => CookieHealth::Unavailable,
            };
            if !matches!(account.profile.health, CookieHealth::Unavailable) {
                account.profile.last_verified = Some(utc_now());
            }
        }
        self.save(&data)?;
        Ok(data.into_profiles())
    }

    pub async fn refresh_missing_avatars(&self, client: &RobloxClient) -> Result<Vec<AccountDto>> {
        let mut data = self.read()?;
        let mut changed = false;
        for account in &mut data.accounts {
            if account.profile.avatar_url.is_none()
                && let Some(avatar_url) = client.avatar_headshot(account.profile.user_id).await
            {
                account.profile.avatar_url = Some(avatar_url);
                changed = true;
            }
        }
        if changed {
            self.save(&data)?;
        }
        Ok(data.into_profiles())
    }

    pub fn delete(&self, id: Uuid) -> Result<Vec<AccountDto>> {
        let mut data = self.read()?;
        let previous_count = data.accounts.len();
        data.accounts.retain(|account| account.profile.id != id);
        if data.accounts.len() != previous_count {
            self.save(&data)?;
        }
        Ok(data.into_profiles())
    }

    pub fn set_groups(&self, id: Uuid, groups: Vec<String>) -> Result<Vec<AccountDto>> {
        let mut names: Vec<String> = Vec::new();
        for group in groups {
            let group = group.trim();
            if group.is_empty() {
                continue;
            }
            if group.chars().count() > 32
                || group.chars().any(char::is_control)
                || group.contains(',')
            {
                return Err(AppError::InvalidGroups);
            }
            if !names
                .iter()
                .any(|name| name.to_lowercase() == group.to_lowercase())
            {
                names.push(group.to_owned());
            }
            if names.len() > 20 {
                return Err(AppError::InvalidGroups);
            }
        }
        let mut data = self.read()?;
        let account = data
            .accounts
            .iter_mut()
            .find(|account| account.profile.id == id)
            .ok_or(AppError::AccountMissing)?;
        account.profile.groups = names;
        self.save(&data)?;
        Ok(data.into_profiles())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_can_be_updated_reopened_and_removed_without_secret_ipc_fields() {
        let root = std::env::temp_dir().join(format!("rbxdeck-test-{}", Uuid::new_v4()));
        let user = || RobloxUser {
            id: 123,
            name: "SyntheticVaultUser".into(),
            display_name: "Synthetic".into(),
        };
        let vault = Vault::open(root.clone()).unwrap();
        assert!(matches!(
            Vault::open(root.clone()),
            Err(AppError::InstanceLock)
        ));
        let created = vault
            .add(user(), Zeroizing::new("synthetic-session-a".into()), None)
            .unwrap();
        vault
            .set_groups(created[0].id, vec![" Main ".into(), "main".into()])
            .unwrap();
        let updated = vault
            .add(user(), Zeroizing::new("synthetic-session-b".into()), None)
            .unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].id, created[0].id);
        assert_eq!(updated[0].groups, ["Main"]);
        let payload = serde_json::to_value(&updated[0]).unwrap();
        assert!(payload.get("cookie").is_none());
        assert!(!payload.to_string().contains("synthetic-session"));
        let on_disk = fs::read(root.join("vault.bin")).unwrap();
        for text in [b"SyntheticVaultUser".as_slice(), b"synthetic-session-b"] {
            assert!(!on_disk.windows(text.len()).any(|window| window == text));
        }
        drop(vault);
        let reopened = Vault::open(root.clone()).unwrap();
        let reopened_accounts = reopened.list().unwrap();
        assert_eq!(reopened_accounts[0].id, created[0].id);
        assert_eq!(reopened_accounts[0].groups, ["Main"]);
        assert!(reopened.delete(created[0].id).unwrap().is_empty());
        assert!(reopened.list().unwrap().is_empty());
        drop(reopened);
        fs::remove_dir_all(root).unwrap();
    }
}
