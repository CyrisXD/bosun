//! The bot list's arrangement: sections the owner made, folders in them and which row sits where.
//! Kept on the daemon so every app and phone on this host shows the same list. The sort and what
//! is folded stay with each app.

use std::collections::HashSet;

use bosun_proto::*;

use crate::Daemon;
use crate::error::{RpcErr, RpcResult};

const KEY: &str = "side_layout";
/// The list of every machine an app connects to, as one (the app's "All machines together"):
/// kept on the owner's own computer, its rows named `bot:<host id>/<bot id>`.
const KEY_ALL: &str = "side_layout_all";
pub const KINDS: [&str; 4] = ["project", "bot", "automation", "group"];
pub const NAME_MAX: usize = 60;
const MAX_SECTIONS: usize = 50;
const MAX_FOLDERS: usize = 500;
const MAX_ROWS: usize = 10_000;

/// The list before the owner changed anything: one section a kind, as the list always looked.
pub fn starting_layout() -> SideLayout {
    let section = |id: &str, name: &str, kind: &str, icon: &str| SideSection {
        id: id.into(),
        name: name.into(),
        kinds: vec![kind.into()],
        icon: icon.into(),
    };
    SideLayout {
        rev: 0,
        sections: vec![
            section("s_projects", "Projects", "project", "folder"),
            section("s_bots", "Agents", "bot", "bot"),
            section("s_automations", "Automations", "automation", "clock"),
            section("s_groups", "Groups", "group", "users"),
        ],
        folders: vec![],
        places: vec![],
        order: vec![],
    }
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn clean_name(name: &str, what: &str) -> RpcResult<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(RpcErr::invalid(format!("Give the {what} a name.")));
    }
    if n.chars().count() > NAME_MAX {
        return Err(RpcErr::invalid(format!("A {what} name is {NAME_MAX} characters at most.")));
    }
    Ok(n.to_string())
}

/// Row keys are `bot:<id>` or `group:<id>`; in the list of every machine, `bot:<host id>/<id>`.
fn row_key_ok(key: &str) -> bool {
    key.strip_prefix("bot:").or_else(|| key.strip_prefix("group:")).is_some_and(|rest| {
        match rest.split_once('/') {
            Some((host, id)) => id_ok(host) && id_ok(id),
            None => id_ok(rest),
        }
    })
}

/// Check a layout an app sent and tidy what can be tidied: refs to folders or sections that are
/// gone are dropped, every kind gets one home. Bad names and ids are refused.
pub fn validate(mut l: SideLayout) -> RpcResult<SideLayout> {
    if l.sections.is_empty() {
        return Err(RpcErr::invalid("Keep at least one section."));
    }
    if l.sections.len() > MAX_SECTIONS
        || l.folders.len() > MAX_FOLDERS
        || l.places.len() > MAX_ROWS
        || l.order.len() > MAX_ROWS
    {
        return Err(RpcErr::invalid("Too many sections, folders or rows."));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut homed = HashSet::new();
    for s in &mut l.sections {
        if !id_ok(&s.id) || !ids.insert(s.id.clone()) {
            return Err(RpcErr::invalid(format!("Bad section id {:?}.", s.id)));
        }
        s.name = clean_name(&s.name, "section")?;
        if !names.insert(s.name.to_lowercase()) {
            return Err(RpcErr::invalid("There is already a section with that name."));
        }
        s.kinds.retain(|k| KINDS.contains(&k.as_str()) && homed.insert(k.clone()));
        // An icon the apps do not know is drawn as their default; one that is not a plain name is dropped.
        if s.icon.len() > 32
            || !s.icon.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            s.icon.clear();
        }
    }
    for k in KINDS {
        if !homed.contains(k) {
            l.sections[0].kinds.push(k.to_string());
        }
    }
    let sections: HashSet<String> = l.sections.iter().map(|s| s.id.clone()).collect();
    let mut folder_names = HashSet::new();
    for f in &mut l.folders {
        if !id_ok(&f.id) || !ids.insert(f.id.clone()) {
            return Err(RpcErr::invalid(format!("Bad folder id {:?}.", f.id)));
        }
        if !sections.contains(&f.section) {
            return Err(RpcErr::invalid("A folder must be in a section."));
        }
        f.name = clean_name(&f.name, "folder")?;
        if !folder_names.insert((f.section.clone(), f.name.to_lowercase())) {
            return Err(RpcErr::invalid("There is already a folder with that name in that section."));
        }
    }
    let folder_section = |id: &str| l.folders.iter().find(|f| f.id == id).map(|f| f.section.clone());
    let mut seen = HashSet::new();
    let mut places = Vec::new();
    for mut p in std::mem::take(&mut l.places) {
        if !row_key_ok(&p.key) || !id_ok(&p.section) || !seen.insert(p.key.clone()) {
            continue;
        }
        if let Some(fid) = p.folder.clone() {
            match folder_section(&fid) {
                Some(s) => p.section = s,
                None => p.folder = None,
            }
        }
        if sections.contains(&p.section) {
            places.push(p);
        }
    }
    l.places = places;
    let mut seen = HashSet::new();
    let folders: HashSet<String> = l.folders.iter().map(|f| f.id.clone()).collect();
    l.order.retain(|k| {
        let ok = row_key_ok(k) || k.strip_prefix("folder:").is_some_and(|f| folders.contains(f));
        ok && seen.insert(k.clone())
    });
    Ok(l)
}

impl Daemon {
    fn stored_side(&self) -> SideLayout {
        self.stored_layout(KEY)
    }

    fn stored_layout(&self, key: &str) -> SideLayout {
        self.db
            .kv_get(key)
            .ok()
            .flatten()
            .and_then(|s| {
                serde_json::from_str(&s)
                    .inspect_err(|e| {
                        tracing::warn!("the agent list's layout could not be read, so it starts over: {e}")
                    })
                    .ok()
            })
            .unwrap_or_else(starting_layout)
    }

    /// The layout, less rows whose bot or group is gone.
    pub fn side_layout(&self) -> RpcResult<SideLayout> {
        let mut l = self.stored_side();
        let mut live: HashSet<String> = self
            .db
            .bots()?
            .into_iter()
            .filter(|b| b.kind != BotKind::Main)
            .map(|b| format!("bot:{}", b.id))
            .collect();
        live.extend(self.list_groups()?.into_iter().map(|g| format!("group:{}", g.id)));
        l.places.retain(|p| live.contains(&p.key));
        l.order.retain(|k| k.starts_with("folder:") || live.contains(k));
        Ok(l)
    }

    /// Save a layout. `layout.rev` must be the stored one; otherwise someone else saved in
    /// between and the app reads again.
    pub fn set_side_layout(&self, layout: SideLayout) -> RpcResult<SideLayout> {
        self.save_layout(KEY, layout)?;
        self.side_layout()
    }

    /// The list of every machine as one. Rows of other machines are not known here, so none is
    /// dropped: an app draws only the rows it has.
    pub fn side_layout_all(&self) -> SideLayout {
        self.stored_layout(KEY_ALL)
    }

    pub fn set_side_layout_all(&self, layout: SideLayout) -> RpcResult<SideLayout> {
        self.save_layout(KEY_ALL, layout)
    }

    fn save_layout(&self, key: &str, layout: SideLayout) -> RpcResult<SideLayout> {
        let _write = crate::lock(&self.side_lock);
        let now = self.stored_layout(key);
        if layout.rev != now.rev {
            return Err(RpcErr::new(codes::CONFLICT, "The list was changed elsewhere. Read it again."));
        }
        let mut l = validate(layout)?;
        l.rev = now.rev + 1;
        self.db.kv_set(key, &serde_json::to_string(&l)?)?;
        self.hub.changed("side");
        Ok(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: &str, name: &str, section: &str) -> SideFolder {
        SideFolder { id: id.into(), name: name.into(), section: section.into() }
    }

    #[test]
    fn rows_of_every_machine_are_named_by_their_machine() {
        assert!(row_key_ok("bot:b1"));
        assert!(row_key_ok("bot:host_a/b1"));
        assert!(row_key_ok("group:host_a/g1"));
        assert!(!row_key_ok("bot:host_a/"));
        assert!(!row_key_ok("bot:a/b/c"));
        assert!(!row_key_ok("bot:../b1"));
    }

    #[test]
    fn icons_are_plain_names_or_nothing() {
        let mut l = starting_layout();
        l.sections[0].icon = "briefcase".into();
        l.sections[1].icon = "<svg>".into();
        let l = validate(l).unwrap();
        assert_eq!(l.sections[0].icon, "briefcase");
        assert_eq!(l.sections[1].icon, "");
    }

    #[test]
    fn starting_layout_has_a_home_for_every_kind() {
        let l = validate(starting_layout()).unwrap();
        let kinds: Vec<_> = l.sections.iter().flat_map(|s| s.kinds.clone()).collect();
        assert_eq!(kinds, KINDS);
    }

    #[test]
    fn names_are_needed_trimmed_and_new() {
        let mut l = starting_layout();
        l.sections[1].name = "  Work  ".into();
        assert_eq!(validate(l.clone()).unwrap().sections[1].name, "Work");
        l.sections[2].name = "work".into();
        assert!(validate(l.clone()).is_err());
        l.sections[2].name = " ".into();
        assert!(validate(l.clone()).is_err());
        l.sections[2].name = "x".repeat(61);
        assert!(validate(l).is_err());
        let mut l = starting_layout();
        l.sections.clear();
        assert!(validate(l).is_err());
    }

    #[test]
    fn kinds_without_a_home_go_to_the_first_section_and_each_has_one() {
        let mut l = starting_layout();
        l.sections.remove(2);
        l.sections[1].kinds.push("project".into());
        let l = validate(l).unwrap();
        assert_eq!(l.sections[0].kinds, ["project", "automation"]);
        assert_eq!(l.sections[1].kinds, ["bot"]);
    }

    #[test]
    fn folders_need_a_section_and_places_follow_their_folder() {
        let mut l = starting_layout();
        l.folders.push(folder("f1", "Clients", "nope"));
        assert!(validate(l.clone()).is_err());
        l.folders[0].section = "s_bots".into();
        l.places = vec![
            SidePlace { key: "bot:a".into(), section: "s_projects".into(), folder: Some("f1".into()) },
            SidePlace { key: "bot:b".into(), section: "s_projects".into(), folder: Some("gone".into()) },
            SidePlace { key: "bot:c".into(), section: "gone".into(), folder: None },
            SidePlace { key: "bot:a".into(), section: "s_groups".into(), folder: None },
            SidePlace { key: "evil".into(), section: "s_groups".into(), folder: None },
        ];
        l.order = vec!["bot:a".into(), "folder:f1".into(), "folder:gone".into(), "bot:a".into(), "x".into()];
        let l = validate(l).unwrap();
        assert_eq!(l.places.len(), 2);
        assert_eq!((l.places[0].section.as_str(), l.places[0].folder.as_deref()), ("s_bots", Some("f1")));
        assert_eq!((l.places[1].section.as_str(), l.places[1].folder.as_deref()), ("s_projects", None));
        assert_eq!(l.order, ["bot:a", "folder:f1"]);
    }

    #[test]
    fn ids_are_plain_and_unique() {
        let mut l = starting_layout();
        l.sections[0].id = "a b".into();
        assert!(validate(l).is_err());
        let mut l = starting_layout();
        l.folders.push(folder("s_bots", "Clash", "s_bots"));
        assert!(validate(l).is_err());
    }
}
