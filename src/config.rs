//! `authlib-patcher.toml`: remembered routes and options.

use crate::errors::UserError;
use crate::tr;
use anyhow::{Context as _, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "authlib-patcher.toml";

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Config {
    pub base: Option<String>,
    pub join: Option<String>,
    pub has_joined: Option<String>,
    pub profile: Option<String>,
    pub textures: Option<bool>,
    pub signatures: Option<bool>,
    pub user_api: Option<bool>,
    /// Empty string = don't set a User-Agent.
    pub user_agent: Option<String>,
    pub log_message: Option<bool>,
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Explicit path, else `./authlib-patcher.toml`, else the one next to the executable.
pub fn locate(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    let cwd = PathBuf::from(FILE_NAME);
    if cwd.is_file() {
        return std::path::absolute(&cwd).ok().or(Some(cwd));
    }
    exe_dir().map(|d| d.join(FILE_NAME)).filter(|p| p.is_file())
}

/// Where a new config is written when none exists yet.
pub fn default_save_path(prefer_exe_dir: bool) -> PathBuf {
    match exe_dir() {
        Some(d) if prefer_exe_dir => d.join(FILE_NAME),
        _ => std::path::absolute(FILE_NAME).unwrap_or_else(|_| PathBuf::from(FILE_NAME)),
    }
}

pub fn load(path: &Path) -> Result<Config> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            anyhow::Error::new(UserError::NotFound(path.to_path_buf()))
        } else {
            anyhow::Error::new(e)
        }
    })?;
    toml::from_str(&text).map_err(|e| UserError::Config { path: path.to_path_buf(), msg: e.message().to_string() }.into())
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// Writes the config with explanatory comments.
pub fn save(path: &Path, c: &Config) -> Result<()> {
    let opt = |k: &str, v: &Option<String>| match v {
        Some(v) => format!("{k} = {}\n", q(v)),
        None => format!("# {k} = \"\"\n"),
    };
    let flag = |k: &str, v: Option<bool>| format!("{k} = {}\n", v.unwrap_or(true));
    let mut s = String::new();
    s += tr!(
        "# authlib-patcher settings (used by the wizard and `patch`; command-line flags override them)\n\n",
        "# Настройки authlib-patcher (используются мастером и `patch`; флаги командной строки важнее)\n\n"
    );
    s += tr!("# Base URL of your auth server\n", "# Базовый URL вашего сервера авторизации\n");
    s += &opt("base", &c.base);
    s += tr!(
        "\n# Routes: relative to base or full URLs. {uuid} = player UUID without dashes\n",
        "\n# Маршруты: относительно base или полные URL. {uuid} = UUID игрока без дефисов\n"
    );
    s += &opt("join", &c.join);
    s += &opt("has-joined", &c.has_joined);
    s += &opt("profile", &c.profile);
    s += tr!(
        "\n# Extra patches: skins from any domain, accept unsigned textures, offline chat/servers/realms\n",
        "\n# Доп. патчи: скины с любых доменов, текстуры без подписи, офлайн-доступ к чату/серверам/Realms\n"
    );
    s += &flag("textures", c.textures);
    s += &flag("signatures", c.signatures);
    s += &flag("user-api", c.user_api);
    s += tr!(
        "\n# User-Agent header for all authlib requests (helps against Cloudflare blocking). \"\" = Java's default\n",
        "\n# Заголовок User-Agent во всех запросах authlib (против блокировки Cloudflare). \"\" = стандартный Java\n"
    );
    s += &format!(
        "user-agent = {}\n",
        q(c.user_agent.as_deref().unwrap_or(crate::patch::DEFAULT_USER_AGENT))
    );
    s += tr!(
        "\n# Print \"[authlib-patcher] patched authlib loaded: ...\" to the game/server log\n",
        "\n# Писать \"[authlib-patcher] patched authlib loaded: ...\" в лог игры/сервера\n"
    );
    s += &flag("log-message", c.log_message);
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, s).with_context(|| path.display().to_string())
}
