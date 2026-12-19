//! Which Claude account a Claude config folder is signed in to: the plan organisation in the
//! `oauthAccount` of its `.claude.json`, kept as a digest. Only that one field is taken; the
//! parser skips the e-mail and names next to it, and nothing else is kept.

use crate::discovery::{claude_config_roots, Env, ExtraPaths};
use crate::model::{claude_account, is_uuid};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Config {
    #[serde(rename = "oauthAccount")]
    oauth_account: Option<OAuthAccount>,
}

#[derive(Deserialize)]
struct OAuthAccount {
    #[serde(rename = "organizationUuid")]
    organization_uuid: Option<String>,
}

fn env_config_dirs(env: &Env) -> Vec<PathBuf> {
    let Some(list) = &env.claude_config_dir else { return Vec::new() };
    if Path::new(list.trim()).is_dir() {
        vec![PathBuf::from(list.trim())]
    } else {
        list.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect()
    }
}

/// Whether `root` uses Claude Code's home-level `~/.claude.json`: it is one of the default folders
/// (`~/.claude` or `~/.config/claude`) and was not explicitly named in `CLAUDE_CONFIG_DIR`.
pub(crate) fn is_default_home_config(env: &Env, root: &Path) -> bool {
    let Some(home) = &env.home else { return false };
    let is_default = root == home.join(".claude") || root == home.join(".config").join("claude");
    if !is_default {
        return false;
    }
    let root_canon = std::fs::canonicalize(root).ok();
    !env_config_dirs(env).iter().any(|d| d == root || (root_canon.is_some() && std::fs::canonicalize(d).ok() == root_canon))
}

/// Claude Code keeps this file inside `CLAUDE_CONFIG_DIR` for entries named by it (and for any
/// non-default folder), and in the home folder for its default folders.
pub fn config_file(env: &Env, root: &Path) -> PathBuf {
    if is_default_home_config(env, root)
        && let Some(home) = &env.home
    {
        return home.join(".claude.json");
    }
    root.join(".claude.json")
}

/// Every Claude config folder there is, named as its logs' paths begin, with its settings file.
pub fn roots(env: &Env, extra: &ExtraPaths) -> Vec<(String, PathBuf)> {
    claude_config_roots(env, extra).into_iter().filter(|r| r.is_dir()).map(|r| (crate::accounts::root_key(&r), config_file(env, &r))).collect()
}

/// The account a settings file is signed in to; `Ok(None)` when it names none (signed out, or
/// signed in with an API key).
pub fn signed_in(file: &Path) -> std::io::Result<Option<String>> {
    let cfg: Config = serde_json::from_slice(&std::fs::read(file)?).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(cfg.oauth_account.and_then(|a| a.organization_uuid).filter(|o| is_uuid(o.trim())).map(|o| claude_account(&o)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORG: &str = "7c8d9e0f-1a2b-4c3d-9e4f-5a6b7c8d9e0f";

    #[test]
    fn only_the_organisation_is_taken_as_a_digest() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join(".claude.json");
        std::fs::write(&f, format!(r#"{{"userID":"u","oauthAccount":{{"accountUuid":"a","emailAddress":"someone@example.com","organizationUuid":"{}","displayName":"X"}},"projects":{{}}}}"#, ORG.to_uppercase())).unwrap();
        assert_eq!(signed_in(&f).unwrap(), Some(claude_account(ORG)));
        std::fs::write(&f, r#"{"projects":{}}"#).unwrap();
        assert_eq!(signed_in(&f).unwrap(), None, "signed out");
        std::fs::write(&f, r#"{"oauthAccount":{"organizationUuid":"not-an-id"}}"#).unwrap();
        assert_eq!(signed_in(&f).unwrap(), None);
        std::fs::write(&f, r#"{"oauthAccount":"#).unwrap();
        assert!(signed_in(&f).is_err(), "a file being written is read again later");
    }

    #[test]
    fn the_default_folders_keep_their_settings_in_the_home_folder() {
        let home = PathBuf::from("/h");
        let env = Env { home: Some(home.clone()), roaming: None, local: None, claude_config_dir: None, codex_home: None, antigravity_data_dir: None, t3code_home: None, xdg_data_home: None, opencode_db: None };
        assert_eq!(config_file(&env, &home.join(".claude")), home.join(".claude.json"));
        assert_eq!(config_file(&env, Path::new("/work/claude-b")), PathBuf::from("/work/claude-b/.claude.json"));
        let set = Env { claude_config_dir: Some("/h/.claude".into()), ..env.clone() };
        assert_eq!(config_file(&set, &home.join(".claude")), home.join(".claude/.claude.json"));
        let other = Env { claude_config_dir: Some("/work/b".into()), ..env.clone() };
        assert_eq!(config_file(&other, &home.join(".claude")), home.join(".claude.json"), "default root in extra_paths still uses ~/.claude.json");
        assert_eq!(config_file(&other, &home.join(".config").join("claude")), home.join(".claude.json"));
        assert_eq!(config_file(&other, Path::new("/work/b")), PathBuf::from("/work/b/.claude.json"));
        let both = Env { claude_config_dir: Some("/work/b,/h/.claude".into()), ..env };
        assert_eq!(config_file(&both, &home.join(".claude")), home.join(".claude/.claude.json"));
    }
}
