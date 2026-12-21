use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::Path,
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use super::{key, McpServer};
use crate::{
    database::{ConnectionInput, DatabaseEngine},
    issue::{Issue, IssueCode},
    workspace::{self, Workspace},
};

const MAX_PROFILES: usize = 32;
const MAX_CONNECTIONS: usize = 100;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Config {
    pub(super) profiles: Vec<Profile>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Profile {
    pub(super) id: String,
    name: String,
    pub(super) token: String,
    revision: String,
    #[serde(flatten)]
    pub(super) scope: Scope,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Scope {
    connections: Vec<Grant>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Grant {
    id: String,
    connection: ConnectionInput,
    #[serde(default)]
    remember_password: bool,
    #[serde(default = "read_only")]
    read_only: bool,
}

fn read_only() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    id: Option<String>,
    name: String,
    connections: Vec<Grant>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    profiles: Vec<ProfileSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileSummary {
    id: String,
    name: String,
    connections: Vec<GrantSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GrantSummary {
    id: String,
    name: String,
    engine: DatabaseEngine,
    environment: crate::database::Environment,
    read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Principal {
    id: String,
    revision: String,
}

impl Profile {
    pub(super) fn principal(&self) -> Principal {
        Principal {
            id: self.id.clone(),
            revision: self.revision.clone(),
        }
    }
}

impl Scope {
    pub(super) fn grant(&self, id: &str) -> Result<&Grant, Issue> {
        self.connections
            .iter()
            .find(|grant| grant.id == id)
            .ok_or_else(|| IssueCode::McpProfileDenied.into())
    }

    pub(super) fn has_writable_connections(&self) -> bool {
        self.connections.iter().any(|grant| !grant.is_read_only())
    }

    pub(super) fn available_connections(&self) -> serde_json::Value {
        use serde_json::json;
        let connections = self.connections.iter().map(|grant| {
            let input = &grant.connection;
            (
                grant.id.clone(),
                json!({
                    "name": input.name, "engine": input.engine, "database": input.database,
                    "environment": input.environment, "readOnly": grant.is_read_only(),
                }),
            )
        });
        serde_json::Value::Object(connections.collect())
    }
}

impl Grant {
    fn is_read_only(&self) -> bool {
        self.read_only || self.connection.read_only
    }

    pub(super) async fn input(&self, desktop: &Workspace) -> Result<ConnectionInput, Issue> {
        let mut input = self.connection.clone();
        let mut read_only = self.is_read_only();
        if input.engine != DatabaseEngine::Sqlite {
            let cached = desktop.cached_profile(&self.id).filter(|cached| {
                cached.engine == input.engine
                    && cached.host.trim() == input.host.trim()
                    && cached.port == input.port
                    && cached.user.trim() == input.user.trim()
                    && cached.database.trim() == input.database.trim()
                    && cached.tls == input.tls
                    && cached.tls_ca == input.tls_ca
                    && serde_json::to_value(&cached.ssh).ok()
                        == serde_json::to_value(&input.ssh).ok()
            });
            input.password = match cached {
                Some(cached) => {
                    read_only |= cached.read_only;
                    cached.password
                }
                None if self.remember_password && cfg!(target_os = "macos") => {
                    workspace::saved_password(&input, &self.id)
                        .await?
                        .ok_or(IssueCode::McpConnectionUnavailable)?
                }
                None => return Err(IssueCode::McpConnectionUnavailable.into()),
            };
        }
        input.create_file = false;
        input.read_only = read_only;
        input.mcp_scoped = true;
        Ok(input)
    }
}

impl Config {
    pub(super) fn contains(&self, principal: &Principal) -> bool {
        self.profile(principal).is_some()
    }

    pub(super) fn profile(&self, principal: &Principal) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == principal.id && profile.revision == principal.revision)
    }

    pub(super) fn read(dir: &Path) -> Result<Self, Issue> {
        let file = dir.join("mcp-profiles.json");
        match fs::read(file) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|_| IssueCode::McpProfileInvalid.into())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn persist(&self, dir: &Path) -> Result<(), Issue> {
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file_mut(), self)
            .map_err(|_| IssueCode::McpProfileInvalid)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(dir.join("mcp-profiles.json"))
            .map_err(|error| error.error)?;
        Ok(())
    }

    fn settings(&self) -> Settings {
        Settings {
            profiles: self
                .profiles
                .iter()
                .map(|profile| ProfileSummary {
                    id: profile.id.clone(),
                    name: profile.name.clone(),
                    connections: profile
                        .scope
                        .connections
                        .iter()
                        .map(|grant| GrantSummary {
                            id: grant.id.clone(),
                            name: grant.connection.name.clone(),
                            engine: grant.connection.engine,
                            environment: grant.connection.environment,
                            read_only: grant.is_read_only(),
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    pub(super) fn save(&mut self, input: ProfileInput) -> Result<(), Issue> {
        let name = input.name.trim();
        if name.is_empty()
            || name.chars().count() > 80
            || name.chars().any(char::is_control)
            || self.profiles.iter().any(|profile| {
                Some(&profile.id) != input.id.as_ref()
                    && profile.name.to_lowercase() == name.to_lowercase()
            })
            || input.connections.is_empty()
            || input.connections.len() > MAX_CONNECTIONS
        {
            return Err(IssueCode::McpProfileInvalid.into());
        }
        let mut ids = HashSet::new();
        let mut connections = input.connections;
        for grant in &mut connections {
            if grant.id.is_empty()
                || grant.id.len() > 255
                || !ids.insert(grant.id.clone())
                || grant.connection.name.trim().is_empty()
            {
                return Err(IssueCode::McpProfileInvalid.into());
            }
            grant.connection.password.clear();
            grant.connection.create_file = false;
        }
        let (id, token) = if let Some(id) = input.id {
            let existing = self
                .profiles
                .iter()
                .find(|profile| profile.id == id)
                .ok_or(IssueCode::McpProfileInvalid)?;
            (id, existing.token.clone())
        } else {
            if self.profiles.len() >= MAX_PROFILES {
                return Err(IssueCode::McpProfileInvalid.into());
            }
            (uuid::Uuid::new_v4().simple().to_string(), key())
        };
        let profile = Profile {
            id,
            name: name.into(),
            token,
            revision: key(),
            scope: Scope { connections },
        };
        if let Some(existing) = self
            .profiles
            .iter_mut()
            .find(|existing| existing.id == profile.id)
        {
            *existing = profile;
        } else {
            self.profiles.push(profile);
        }
        Ok(())
    }
}

impl Config {
    pub(super) fn apply_action(&mut self, id: &str, action: ProfileAction) -> Result<(), Issue> {
        let position = self
            .profiles
            .iter()
            .position(|profile| profile.id == id)
            .ok_or(IssueCode::McpProfileInvalid)?;
        match action {
            ProfileAction::Rotate => {
                self.profiles[position].token = key();
                self.profiles[position].revision = key();
            }
            ProfileAction::Delete => {
                self.profiles.remove(position);
            }
        }
        Ok(())
    }
}

impl McpServer {
    pub(super) fn config(&self, app: &AppHandle) -> Result<std::sync::Arc<Mutex<Config>>, Issue> {
        let mut config = self.config.lock().unwrap();
        if let Some(config) = &*config {
            return Ok(config.clone());
        }
        let current = std::sync::Arc::new(Mutex::new(Config::read(
            &app.path()
                .app_config_dir()
                .map_err(|error| Issue::detail(IssueCode::AppError, error))?,
        )?));
        *config = Some(current.clone());
        Ok(current)
    }

    async fn modify_config(
        &self,
        app: &AppHandle,
        update: impl FnOnce(&mut Config) -> Result<(), Issue>,
    ) -> Result<Settings, Issue> {
        let running = self.running.lock().await;
        let config = self.config(app)?;
        let mut config = config.lock().unwrap();
        let mut next = config.clone();
        update(&mut next)?;
        let dir = app
            .path()
            .app_config_dir()
            .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
        next.persist(&dir)?;
        *config = next;
        if let Some(running) = running.as_ref() {
            running.endpoint.invalidate(&config);
        }
        Ok(config.settings())
    }
}

#[tauri::command]
pub fn mcp_profiles(server: State<'_, McpServer>, app: AppHandle) -> Result<Settings, Issue> {
    Ok(server.config(&app)?.lock().unwrap().settings())
}

#[tauri::command]
pub async fn mcp_save_profile(
    server: State<'_, McpServer>,
    app: AppHandle,
    input: ProfileInput,
) -> Result<Settings, Issue> {
    server
        .modify_config(&app, |config| config.save(input))
        .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileAction {
    Rotate,
    Delete,
}

#[tauri::command]
pub async fn mcp_profile_action(
    server: State<'_, McpServer>,
    app: AppHandle,
    id: String,
    action: ProfileAction,
) -> Result<Settings, Issue> {
    server
        .modify_config(&app, |config| config.apply_action(&id, action))
        .await
}

#[tauri::command]
pub fn mcp_profile_token(
    server: State<'_, McpServer>,
    app: AppHandle,
    id: String,
) -> Result<String, Issue> {
    let config = server.config(&app)?;
    let config = config.lock().unwrap();
    config
        .profiles
        .iter()
        .find(|profile| profile.id == id)
        .map(|profile| profile.token.clone())
        .ok_or_else(|| IssueCode::McpProfileDenied.into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn restores_named_profiles_and_ignores_obsolete_shared_access() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        fs::write(path.join("mcp-token"), "fixture").unwrap();
        let mut config = Config::read(path).unwrap();
        assert!(config.profiles.is_empty());
        config.save(serde_json::from_value(json!({
            "name": "Assistant", "connections": [{
                "id": "reporting", "connection": {
                    "name": "Reporting", "host": "localhost", "port": 3306,
                    "database": "reporting", "user": "reader", "password": "fixture-password"
                }
            }]
        })).unwrap()).unwrap();
        let mut old_config = serde_json::to_value(&config).unwrap();
        old_config["legacy"] = json!(true);
        let path_to_config = path.join("mcp-profiles.json");
        fs::write(&path_to_config, serde_json::to_vec(&old_config).unwrap()).unwrap();

        let restored = Config::read(path).unwrap();
        assert_eq!(restored.profiles[0].token, config.profiles[0].token);
        restored.persist(path).unwrap();

        let stored = fs::read_to_string(path_to_config).unwrap();
        assert!(!stored.contains("fixture-password"));
        assert!(!stored.contains("\"password\""));
        assert!(!stored.contains("\"legacy\""));
        let settings = serde_json::to_value(restored.settings()).unwrap();
        assert_eq!(settings["profiles"][0]["connections"][0]["readOnly"], true);
        assert!(settings["profiles"][0]["token"].is_null());
    }
}
