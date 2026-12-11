//! Claude Code's "do you trust this folder?" question, answered from Bosun.
//!
//! Claude Code keeps the answer per account in `<config dir>/.claude.json` (`~/.claude.json`
//! for the default account) as `projects["<folder>"].hasTrustDialogAccepted`. In a terminal it
//! asks on first use of a folder, which would stop a worker dead. Bosun asks the owner once, with
//! a card, and writes the flag on Allow. A folder is trusted when it or a folder above it is.

use std::path::{Path, PathBuf};

use bosun_proto::{Block, Bot};
use serde_json::{Value, json};

use crate::error::{RpcErr, RpcResult};
use crate::turns::TurnCtx;
use crate::{BotStatus, Daemon};

/// Whether `folder`, or a folder above it, is trusted in this Claude Code config file.
pub fn is_trusted(config_file: &Path, folder: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(config_file) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    let projects = &v["projects"];
    folder
        .ancestors()
        .any(|dir| dir.to_str().is_some_and(|key| projects[key]["hasTrustDialogAccepted"] == true))
}

/// Mark folders as trusted in a Claude Code config file, keeping everything else in it. The file
/// is read just before it is written and replaced in one step; a file that is not JSON is left
/// alone.
pub fn set_trusted(config_file: &Path, folders: &[PathBuf]) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut v: Value = match std::fs::read_to_string(config_file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            Error::new(ErrorKind::InvalidData, format!("{} is not JSON: {e}", config_file.display()))
        })?,
        Err(e) if e.kind() == ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e),
    };
    let Some(root) = v.as_object_mut() else {
        return Err(Error::new(ErrorKind::InvalidData, "the config file is not a JSON object"));
    };
    let projects = root.entry("projects").or_insert_with(|| json!({}));
    let Some(projects) = projects.as_object_mut() else {
        return Err(Error::new(ErrorKind::InvalidData, "\"projects\" in the config file is not an object"));
    };
    for folder in folders {
        let Some(key) = folder.to_str() else { continue };
        let entry = projects.entry(key).or_insert_with(|| json!({}));
        if let Some(entry) = entry.as_object_mut() {
            entry.insert("hasTrustDialogAccepted".into(), Value::Bool(true));
        }
    }
    if let Some(dir) = config_file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mode = std::fs::metadata(config_file).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o600);
    let tmp = config_file.with_extension(format!("json.bosun-{}", std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&tmp)?;
    f.write_all(serde_json::to_string_pretty(&v)?.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, config_file)
}

impl Daemon {
    /// The config file of the Claude Code account whose config dir is `account_dir`; `None` is
    /// the account the daemon's own environment points at.
    pub fn claude_config_file(&self, account_dir: Option<&Path>) -> PathBuf {
        match account_dir.map(Path::to_path_buf).or_else(|| self.config.claude_config_dir.clone()) {
            Some(dir) => dir.join(".claude.json"),
            None => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".claude.json"),
        }
    }

    /// Make sure Claude Code trusts `folder` for this account before an agent runs there. If it
    /// does not, the owner gets one card; Allow writes the trust flag (for `folder` and for
    /// `also`, a worktree inside or beside it), anything else refuses.
    pub async fn ensure_claude_trust(
        &self,
        ctx: &TurnCtx,
        bot: &Bot,
        account_dir: Option<&Path>,
        folder: &Path,
        also: Option<&Path>,
    ) -> RpcResult<()> {
        let config_file = self.claude_config_file(account_dir);
        let wanted: Vec<PathBuf> = std::iter::once(folder).chain(also).map(Path::to_path_buf).collect();
        if wanted.iter().all(|f| is_trusted(&config_file, f)) {
            return Ok(());
        }
        let intent = format!("Trust {} for {}'s Claude Code?", folder.display(), bot.name);
        let preview = format!(
            "Claude Code asks this before it works in a folder it has not seen. Allow lets {} and its workers read, edit and run files in {}.",
            bot.name,
            folder.display()
        );
        let payload = json!({ "intent": intent, "config_file": config_file, "folders": wanted });
        let mut expiry = None;
        let card_id = self.post_card(ctx, "trust", payload, |id, expires_at| {
            expiry = expires_at;
            Block::Approval {
                card_id: id.into(),
                tool: String::new(),
                intent,
                preview,
                decision: None,
                expires_at,
            }
        })?;
        let answer = self.wait_card(&card_id, expiry).await;
        self.set_status(&bot.id, BotStatus::Thinking);
        // Allow wrote the flag when the card was answered.
        if wanted.iter().all(|f| is_trusted(&config_file, f)) {
            return Ok(());
        }
        Err(RpcErr::refused(match answer.as_str() {
            "allow" | "always" => {
                format!("Could not write Claude Code's trust setting in {}.", config_file.display())
            }
            "expired" => format!(
                "Nobody answered whether to trust {} for Claude Code, so nothing ran there.",
                folder.display()
            ),
            _ => format!("{} is not trusted for Claude Code, so nothing ran there.", folder.display()),
        }))
    }

    /// The owner allowed a trust card: write the flag it asked for.
    pub fn apply_trust_card(&self, payload: &Value) -> RpcResult<()> {
        let config_file = payload["config_file"].as_str().map(PathBuf::from);
        let folders: Vec<PathBuf> = serde_json::from_value(payload["folders"].clone()).unwrap_or_default();
        let Some(config_file) = config_file.filter(|_| !folders.is_empty()) else {
            return Err(RpcErr::invalid("this card does not say what to trust"));
        };
        set_trusted(&config_file, &folders)
            .map_err(|e| RpcErr::internal(format!("could not write Claude Code's trust setting: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_is_read_and_written_without_losing_the_rest() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(".claude.json");
        let (project, tree) =
            (PathBuf::from("/work/harbor"), PathBuf::from("/work/harbor/.bosun/worktrees/a"));
        // No file yet: nothing is trusted, and writing makes the file, private to the owner.
        assert!(!is_trusted(&file, &project));
        set_trusted(&file, std::slice::from_ref(&project)).unwrap();
        assert!(is_trusted(&file, &project));
        // A folder under a trusted one is trusted; a sibling and the parent are not.
        assert!(is_trusted(&file, &tree));
        assert!(!is_trusted(&file, Path::new("/work/harbor-two")));
        assert!(!is_trusted(&file, Path::new("/work")));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);

        // An existing file keeps its other settings and its other projects.
        std::fs::write(
            &file,
            r#"{"numStartups":7,"oauthAccount":{"emailAddress":"x@example.invalid"},"projects":{"/other":{"hasTrustDialogAccepted":false,"allowedTools":["Bash"]}}}"#,
        )
        .unwrap();
        assert!(!is_trusted(&file, Path::new("/other")));
        set_trusted(&file, &[PathBuf::from("/other"), tree.clone()]).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["numStartups"], 7);
        assert_eq!(v["oauthAccount"]["emailAddress"], "x@example.invalid");
        assert_eq!(
            v["projects"]["/other"],
            json!({ "hasTrustDialogAccepted": true, "allowedTools": ["Bash"] })
        );
        assert!(is_trusted(&file, &tree) && !is_trusted(&file, &project));

        // A file that is not JSON is left as it is.
        std::fs::write(&file, "not json").unwrap();
        assert!(set_trusted(&file, std::slice::from_ref(&project)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    }
}
