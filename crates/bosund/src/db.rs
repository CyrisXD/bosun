//! SQLite storage: one database file, migrations applied on open.

use std::path::Path;
use std::sync::Mutex;

use bosun_proto::*;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{RpcErr, RpcResult};

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_init.sql"),
    include_str!("../migrations/002_agents.sql"),
    include_str!("../migrations/003_workers.sql"),
    include_str!("../migrations/004_vault.sql"),
    include_str!("../migrations/005_projects.sql"),
    include_str!("../migrations/006_bot_settings.sql"),
    include_str!("../migrations/007_worker_task.sql"),
    include_str!("../migrations/008_devices.sql"),
    include_str!("../migrations/009_usage.sql"),
    include_str!("../migrations/010_main_bot.sql"),
    include_str!("../migrations/011_account_identity.sql"),
    include_str!("../migrations/012_memory.sql"),
    include_str!("../migrations/013_library.sql"),
    include_str!("../migrations/014_member_joined.sql"),
];

pub struct Db {
    conn: Mutex<Connection>,
}

pub fn new_id(prefix: &str) -> String {
    let hex = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}_{}", &hex[..12])
}

/// What a message says when the daemon stopped while its turn waited for a usage limit.
pub fn limit_interrupted(resets_at: Option<i64>) -> String {
    format!(
        "Interrupted: the daemon stopped while this waited for the usage limit{}. Send it again.",
        resets_at.map(|t| format!(" (resets {})", local_time(t))).unwrap_or_default()
    )
}

/// A time as the owner reads it: "3:00 pm", with the day when it is not today.
pub fn local_time(ms: i64) -> String {
    let tz: chrono_tz::Tz = crate::routines::host_timezone().parse().unwrap_or(chrono_tz::UTC);
    let Some(t) = chrono::DateTime::from_timestamp_millis(ms) else { return String::new() };
    let t = t.with_timezone(&tz);
    let today = chrono::Utc::now().with_timezone(&tz).date_naive();
    let clock = t.format("%-I:%M %P").to_string();
    if t.date_naive() == today { clock } else { format!("{} {clock}", t.format("%a %-d %b")) }
}

/// A snake_case/kebab-case enum as its string form.
fn es<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

fn ed<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(s)).map_err(json_err)
}

fn jd<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_str(&s).map_err(json_err)
}

fn json_err(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

fn js<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "null".into())
}

/// A stored card: a question, an approval or a vault request waiting in a chat.
#[derive(Debug, Clone)]
pub struct Card {
    pub id: String,
    pub chat_id: String,
    pub message_id: String,
    pub bot_id: String,
    pub kind: String,
    pub payload: serde_json::Value,
    pub status: String,
    pub answer: Option<String>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
}

const PROJECT_COLS: &str = "id, name, path, colour, icon, default_branch, worktree_root, setup_script, run_commands, env_files, fence, created_at";
const BOT_COLS: &str = "id, kind, name, colour, instructions, harness, model, account, project_id, approval_mode, chat_id, created_at, settings, source, avatar";
const MSG_COLS: &str = "id, chat_id, seq, role, bot_id, blocks, status, created_at";
const ITEM_COLS: &str = "id, bot_id, title, body, status, comments, created_at, updated_at";
const ROUTINE_COLS: &str = "id, bot_id, name, prompt, triggers, filters, active, timezone, in_chat, remember_items, next_run_at, last_run_at, created_at, approval_mode";
const RUN_COLS: &str = "id, routine_id, bot_id, trigger, status, summary, test, started_at, finished_at";
const CARD_COLS: &str =
    "id, chat_id, message_id, bot_id, kind, payload, status, answer, created_at, expires_at";

fn project_row(r: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        name: r.get(1)?,
        path: r.get(2)?,
        colour: r.get(3)?,
        icon: r.get(4)?,
        default_branch: r.get(5)?,
        worktree_root: r.get(6)?,
        setup_script: r.get(7)?,
        run_commands: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(),
        env_files: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
        fence: r.get(10)?,
        created_at: r.get(11)?,
    })
}

fn insert_bot_rows(c: &Connection, b: &Bot) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO chats (id, kind, title, created_at) VALUES (?1, 'bot', ?2, ?3)",
        params![b.chat_id, b.name, b.created_at],
    )?;
    c.execute(
        &format!("INSERT INTO bots ({BOT_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)"),
        params![
            b.id,
            es(&b.kind),
            b.name,
            b.colour,
            b.instructions,
            b.harness,
            b.model,
            b.account,
            b.project_id,
            es(&b.approval_mode),
            b.chat_id,
            b.created_at,
            js(&b.settings),
            b.source,
            b.avatar
        ],
    )?;
    c.execute("INSERT INTO chat_members (chat_id, bot_id) VALUES (?1, ?2)", [&b.chat_id, &b.id])?;
    Ok(())
}

fn bot_row(r: &Row) -> rusqlite::Result<Bot> {
    Ok(Bot {
        id: r.get(0)?,
        kind: ed(r.get(1)?)?,
        name: r.get(2)?,
        colour: r.get(3)?,
        instructions: r.get(4)?,
        harness: r.get(5)?,
        model: r.get(6)?,
        account: r.get(7)?,
        source: r.get(13)?,
        project_id: r.get(8)?,
        approval_mode: ed(r.get(9)?)?,
        settings: serde_json::from_str(&r.get::<_, String>(12)?).unwrap_or_default(),
        chat_id: r.get(10)?,
        status: BotStatus::Idle,
        last_message: None,
        last_message_at: None,
        unread: 0,
        created_at: r.get(11)?,
        limited: false,
        limit_resets_at: None,
        avatar: r.get(14)?,
    })
}

/// A session id with the memory it started with and was last told (JSON).
pub type SessionMemory = (String, Option<String>, Option<String>);

fn msg_row(r: &Row) -> rusqlite::Result<Message> {
    Ok(Message {
        id: r.get(0)?,
        chat_id: r.get(1)?,
        seq: r.get(2)?,
        role: ed(r.get(3)?)?,
        bot_id: r.get(4)?,
        blocks: jd(r.get(5)?)?,
        status: ed(r.get(6)?)?,
        created_at: r.get(7)?,
    })
}

fn item_row(r: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        id: r.get(0)?,
        bot_id: r.get(1)?,
        title: r.get(2)?,
        body: r.get(3)?,
        status: ed(r.get(4)?)?,
        comments: jd(r.get(5)?)?,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

fn routine_row(r: &Row) -> rusqlite::Result<Routine> {
    Ok(Routine {
        id: r.get(0)?,
        bot_id: r.get(1)?,
        name: r.get(2)?,
        prompt: r.get(3)?,
        triggers: jd(r.get(4)?)?,
        filters: jd(r.get(5)?)?,
        active: r.get(6)?,
        timezone: r.get(7)?,
        in_chat: r.get(8)?,
        remember_items: r.get(9)?,
        approval_mode: r.get::<_, Option<String>>(13)?.map(ed).transpose()?,
        next_run_at: r.get(10)?,
        last_run_at: r.get(11)?,
        created_at: r.get(12)?,
    })
}

fn run_row(r: &Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: r.get(0)?,
        routine_id: r.get(1)?,
        bot_id: r.get(2)?,
        trigger: r.get(3)?,
        status: r.get(4)?,
        summary: r.get(5)?,
        test: r.get(6)?,
        started_at: r.get(7)?,
        finished_at: r.get(8)?,
    })
}

fn card_row(r: &Row) -> rusqlite::Result<Card> {
    Ok(Card {
        id: r.get(0)?,
        chat_id: r.get(1)?,
        message_id: r.get(2)?,
        bot_id: r.get(3)?,
        kind: r.get(4)?,
        payload: jd(r.get(5)?)?,
        status: r.get(6)?,
        answer: r.get(7)?,
        created_at: r.get(8)?,
        expires_at: r.get(9)?,
    })
}

/// A worker with the fields only the daemon needs.
#[derive(Debug, Clone)]
pub struct WorkerRow {
    pub w: Worker,
    pub repo: String,
    /// "interactive" or "oneshot".
    pub mode: String,
    /// "", "open", "merged" or "closed".
    pub pr_state: String,
    pub chat_id: String,
    pub message_id: String,
    pub hook_token: String,
}

const WORKER_COLS: &str = "id, bot_id, project_id, name, branch, worktree, harness, status, status_line, summary, \
     term_id, pr_url, created_at, finished_at, repo, mode, pr_state, chat_id, message_id, hook_token, task";

fn worker_row(r: &Row) -> rusqlite::Result<WorkerRow> {
    Ok(WorkerRow {
        w: Worker {
            id: r.get(0)?,
            bot_id: r.get(1)?,
            project_id: r.get(2)?,
            name: r.get(3)?,
            branch: r.get(4)?,
            worktree: r.get(5)?,
            harness: r.get(6)?,
            task: r.get(20)?,
            status: r.get(7)?,
            status_line: r.get(8)?,
            summary: r.get(9)?,
            term_id: r.get(10)?,
            pr_url: r.get(11)?,
            created_at: r.get(12)?,
            finished_at: r.get(13)?,
        },
        repo: r.get(14)?,
        mode: r.get(15)?,
        pr_state: r.get(16)?,
        chat_id: r.get(17)?,
        message_id: r.get(18)?,
        hook_token: r.get(19)?,
    })
}

fn list<T>(
    c: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
    f: fn(&Row) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    c.prepare(sql)?.query_map(p, f)?.collect()
}

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            conn.execute_batch(&format!("BEGIN;\n{sql}\nPRAGMA user_version = {};\nCOMMIT;", i + 1))?;
        }
        // Columns added without a numbered migration, so branches that add migrations of their
        // own do not collide: each is added once, when it is missing.
        let has = |table: &str, column: &str| -> rusqlite::Result<bool> {
            let mut st =
                conn.prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"))?;
            st.exists([column])
        };
        if !has("bots", "source")? {
            conn.execute_batch("ALTER TABLE bots ADD COLUMN source TEXT;")?;
        }
        if !has("bots", "avatar")? {
            conn.execute_batch("ALTER TABLE bots ADD COLUMN avatar TEXT;")?;
        }
        // Devices paired before roles were the owner's own: they keep full control.
        if !has("devices", "added_by")? {
            conn.execute_batch(
                "ALTER TABLE devices ADD COLUMN added_by TEXT; \
                 ALTER TABLE devices ADD COLUMN full_control INTEGER NOT NULL DEFAULT 1;",
            )?;
        }
        // Managers still on the old default instructions ("never write code") get the new ones.
        conn.execute(
            "UPDATE bots SET instructions = ?1 WHERE instructions = ?2",
            [crate::prompt::PROJECT_MANAGER, crate::prompt::PROJECT_MANAGER_BEFORE_WORK_MODE],
        )?;
        // What the owner has read, per chat. Chats from before it start read, so an upgrade does
        // not light up every old reply.
        let reads_existed: bool = conn
            .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'chat_reads'")?
            .exists([])?;
        if !reads_existed {
            conn.execute_batch(
                "CREATE TABLE chat_reads (
                   chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE, seq INTEGER NOT NULL
                 );
                 INSERT INTO chat_reads (chat_id, seq) SELECT chat_id, MAX(seq) FROM messages GROUP BY chat_id;",
            )?;
        }
        // How full the model's context was at a turn's last model call, as the agent reported it.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS turn_context (
               message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, tokens INTEGER NOT NULL
             );",
        )?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// Keep the prompt size of a turn's last model call (see `HarnessEvent::Context`).
    pub fn set_turn_context(&self, message_id: &str, tokens: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO turn_context (message_id, tokens) VALUES (?1, ?2) \
                 ON CONFLICT(message_id) DO UPDATE SET tokens = ?2",
                params![message_id, tokens],
            )
        })?;
        Ok(())
    }

    /// Run `f` with the connection. Calls are short; one connection is enough for one user.
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> RpcResult<T> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&conn).map_err(RpcErr::from)
    }

    // ---- key/value ----
    pub fn kv_get(&self, key: &str) -> RpcResult<Option<String>> {
        self.with(|c| c.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional())
    }
    /// Take a value out: it is gone after, and only one caller gets it.
    pub fn kv_take(&self, key: &str) -> RpcResult<Option<String>> {
        self.with(|c| {
            c.query_row("DELETE FROM kv WHERE key = ?1 RETURNING value", [key], |r| r.get(0)).optional()
        })
    }
    /// Every entry whose key starts with `prefix`.
    pub fn kv_prefix(&self, prefix: &str) -> RpcResult<Vec<(String, String)>> {
        self.with(|c| {
            c.prepare("SELECT key, value FROM kv WHERE substr(key, 1, length(?1)) = ?1")?
                .query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
    }
    pub fn kv_set(&self, key: &str, value: &str) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                [key, value],
            )
        })?;
        Ok(())
    }

    // ---- hosts ----
    /// This daemon's own identity, created on first use.
    pub fn local_host(&self, name: &str, now: i64) -> RpcResult<(String, String, String)> {
        self.with(|c| {
            let found = c
                .query_row("SELECT id, name, tag FROM hosts WHERE is_local = 1", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;
            if let Some(h) = found {
                return Ok(h);
            }
            let id = new_id("host");
            let tag: String = name.split(['.', '-', ' ']).next().unwrap_or(name).chars().take(8).collect();
            c.execute(
                "INSERT INTO hosts (id, name, tag, is_local, created_at) VALUES (?1, ?2, ?3, 1, ?4)",
                params![id, name, tag, now],
            )?;
            Ok((id, name.to_string(), tag))
        })
    }
    pub fn set_local_host(&self, name: &str, tag: &str) -> RpcResult<()> {
        self.with(|c| c.execute("UPDATE hosts SET name = ?1, tag = ?2 WHERE is_local = 1", [name, tag]))?;
        Ok(())
    }

    // ---- projects ----
    pub fn projects(&self) -> RpcResult<Vec<Project>> {
        self.with(|c| {
            list(c, &format!("SELECT {PROJECT_COLS} FROM projects ORDER BY created_at"), [], project_row)
        })
    }
    pub fn project(&self, id: &str) -> RpcResult<Project> {
        self.projects()?.into_iter().find(|p| p.id == id).ok_or_else(|| RpcErr::not_found("project"))
    }
    /// The project's manager.
    pub fn project_bot(&self, project_id: &str) -> RpcResult<Option<Bot>> {
        self.with(|c| {
            c.query_row(&format!("SELECT {BOT_COLS} FROM bots WHERE project_id = ?1"), [project_id], bot_row)
                .optional()
        })
    }
    /// Insert a project and its manager together, or neither.
    pub fn add_project(&self, p: &Project, pm: &Bot) -> RpcResult<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                &format!(
                    "INSERT INTO projects ({PROJECT_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"
                ),
                params![
                    p.id,
                    p.name,
                    p.path,
                    p.colour,
                    p.icon,
                    p.default_branch,
                    p.worktree_root,
                    p.setup_script,
                    js(&p.run_commands),
                    js(&p.env_files),
                    p.fence,
                    p.created_at
                ],
            )?;
            insert_bot_rows(&tx, pm)?;
            tx.commit()
        })
        .map_err(|e| {
            if e.message.contains("projects.path") {
                RpcErr::invalid("that folder is a project already")
            } else {
                RpcErr::invalid(format!("could not add the project: {}", e.message))
            }
        })
    }
    /// Give a project that has no bot its manager (data from before M10).
    pub fn add_project_bot(&self, pm: &Bot) -> RpcResult<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            insert_bot_rows(&tx, pm)?;
            tx.commit()
        })
    }
    pub fn save_project(&self, p: &Project) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE projects SET name=?2, colour=?3, icon=?4, default_branch=?5, worktree_root=?6,
                 setup_script=?7, run_commands=?8, env_files=?9, fence=?10 WHERE id=?1",
                params![
                    p.id,
                    p.name,
                    p.colour,
                    p.icon,
                    p.default_branch,
                    p.worktree_root,
                    p.setup_script,
                    js(&p.run_commands),
                    js(&p.env_files),
                    p.fence
                ],
            )
        })?;
        Ok(())
    }
    /// Delete a project and its manager (with the manager's chat) together.
    pub fn remove_project(&self, id: &str) -> RpcResult<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM chats WHERE id IN (SELECT chat_id FROM bots WHERE project_id = ?1)",
                [id],
            )?;
            tx.execute("DELETE FROM bots WHERE project_id = ?1", [id])?;
            tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
            tx.commit()
        })
    }
    /// Notes the M10 migration left: bots that lost their project, as `(bot id, project id)`.
    pub fn take_moved_bots(&self) -> RpcResult<Vec<(String, String)>> {
        self.with(|c| {
            let rows =
                list(c, "SELECT substr(key, 11), value FROM kv WHERE key LIKE 'm10_moved:%'", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            c.execute("DELETE FROM kv WHERE key LIKE 'm10_moved:%'", [])?;
            Ok(rows)
        })
    }

    // ---- paired devices ----
    /// Devices that still have access, newest first.
    pub fn devices(&self) -> RpcResult<Vec<bosun_proto::Device>> {
        self.with(|c| {
            list(
                c,
                "SELECT id, name, created_at, last_seen, added_by, full_control FROM devices WHERE revoked_at IS NULL ORDER BY created_at DESC, id",
                [],
                |r| {
                    Ok(bosun_proto::Device {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        created_at: r.get(2)?,
                        last_seen: r.get(3)?,
                        online: false,
                        added_by: r.get(4)?,
                        full_control: r.get::<_, i64>(5)? != 0,
                    })
                },
            )
        })
    }
    pub fn add_device(&self, d: &bosun_proto::Device, token_hash: &str) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO devices (id, name, token_hash, created_at, last_seen, added_by, full_control) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![d.id, d.name, token_hash, d.created_at, d.last_seen, d.added_by, d.full_control as i64],
            )
        })?;
        Ok(())
    }
    /// The device a token's hash belongs to, unless it was revoked.
    pub fn device_by_hash(&self, token_hash: &str) -> RpcResult<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT id FROM devices WHERE token_hash = ?1 AND revoked_at IS NULL",
                [token_hash],
                |r| r.get(0),
            )
            .optional()
        })
    }
    /// Whether a device with access has full control.
    pub fn device_full_control(&self, id: &str) -> RpcResult<bool> {
        let v: Option<i64> = self.with(|c| {
            c.query_row("SELECT full_control FROM devices WHERE id = ?1 AND revoked_at IS NULL", [id], |r| {
                r.get(0)
            })
            .optional()
        })?;
        Ok(v.is_some_and(|v| v != 0))
    }
    pub fn set_device_full_control(&self, id: &str, on: bool) -> RpcResult<bool> {
        let n = self.with(|c| {
            c.execute(
                "UPDATE devices SET full_control = ?2 WHERE id = ?1 AND revoked_at IS NULL",
                params![id, on as i64],
            )
        })?;
        Ok(n > 0)
    }
    /// Devices with access that `id`'s pairing links added.
    pub fn devices_added_by(&self, id: &str) -> RpcResult<Vec<String>> {
        self.with(|c| {
            list(c, "SELECT id FROM devices WHERE added_by = ?1 AND revoked_at IS NULL", [id], |r| r.get(0))
        })
    }
    pub fn touch_device(&self, id: &str, now: i64) -> RpcResult<()> {
        self.with(|c| c.execute("UPDATE devices SET last_seen = ?2 WHERE id = ?1", params![id, now]))?;
        Ok(())
    }
    /// Returns false when there is no such device with access.
    pub fn revoke_device(&self, id: &str, now: i64) -> RpcResult<bool> {
        let n = self.with(|c| {
            c.execute(
                "UPDATE devices SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
                params![id, now],
            )
        })?;
        Ok(n > 0)
    }

    // ---- accounts ----
    pub fn accounts(&self) -> RpcResult<Vec<Account>> {
        self.with(|c| {
            list(
                c,
                "SELECT id, name, harness, config_dir, fallback_order, kind, provider, base_url, vault_key, model, email, plan \
                 FROM accounts ORDER BY fallback_order, name",
                [],
                |r| {
                    Ok(Account {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        harness: r.get(2)?,
                        config_dir: r.get(3)?,
                        fallback_order: r.get(4)?,
                        kind: r.get(5)?,
                        provider: r.get(6)?,
                        base_url: r.get(7)?,
                        vault_key: r.get(8)?,
                        model: r.get(9)?,
                        email: r.get(10)?,
                        plan: r.get(11)?,
                    })
                },
            )
        })
    }
    pub fn add_account(&self, a: &Account) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO accounts (id, name, harness, config_dir, fallback_order, kind, provider, base_url, vault_key, model, email, plan) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    a.id,
                    a.name,
                    a.harness,
                    a.config_dir,
                    a.fallback_order,
                    a.kind,
                    a.provider,
                    a.base_url,
                    a.vault_key,
                    a.model,
                    a.email,
                    a.plan
                ],
            )
        })
        .map_err(|e| RpcErr::invalid(format!("could not add account: {}", e.message)))?;
        Ok(())
    }
    pub fn remove_account(&self, id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM accounts WHERE id = ?1", [id]))?;
        Ok(())
    }

    // ---- bots ----
    pub fn bots(&self) -> RpcResult<Vec<Bot>> {
        self.with(|c| list(c, &format!("SELECT {BOT_COLS} FROM bots ORDER BY created_at"), [], bot_row))
    }
    pub fn bot(&self, id: &str) -> RpcResult<Bot> {
        self.with(|c| {
            c.query_row(&format!("SELECT {BOT_COLS} FROM bots WHERE id = ?1"), [id], bot_row).optional()
        })?
        .ok_or_else(|| RpcErr::not_found("bot"))
    }
    /// Find a bot by id or (case-insensitive) name.
    pub fn find_bot(&self, key: &str) -> RpcResult<Bot> {
        let lower = key.trim_start_matches('@').to_lowercase();
        self.bots()?
            .into_iter()
            .find(|b| b.id == key || b.name.to_lowercase() == lower)
            .ok_or_else(|| RpcErr::not_found("bot"))
    }
    /// Insert a bot and its own chat.
    pub fn insert_bot(&self, b: &Bot) -> RpcResult<()> {
        self.with(|c| insert_bot_rows(c, b)).map_err(|e| {
            if e.message.contains("bots.project_id") {
                RpcErr::refused("that project already has its project manager")
            } else if e.message.contains("bots.kind") {
                RpcErr::refused("this computer has its main agent already")
            } else {
                e
            }
        })
    }
    pub fn set_avatar(&self, bot_id: &str, avatar: Option<&str>) -> RpcResult<()> {
        self.with(|c| {
            c.execute("UPDATE bots SET avatar = ?2 WHERE id = ?1", params![bot_id, avatar]).map(|_| ())
        })
    }
    pub fn save_bot(&self, b: &Bot) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE bots SET kind=?2, name=?3, colour=?4, instructions=?5, harness=?6, model=?7, account=?8,
                 project_id=?9, approval_mode=?10, settings=?11, source=?12 WHERE id=?1",
                params![
                    b.id,
                    es(&b.kind),
                    b.name,
                    b.colour,
                    b.instructions,
                    b.harness,
                    b.model,
                    b.account,
                    b.project_id,
                    es(&b.approval_mode),
                    js(&b.settings),
                    b.source
                ],
            )?;
            c.execute("UPDATE chats SET title = ?2 WHERE id = ?1", [&b.chat_id, &b.name])
        })?;
        Ok(())
    }
    pub fn delete_bot(&self, b: &Bot) -> RpcResult<()> {
        self.with(|c| {
            c.execute("DELETE FROM bots WHERE id = ?1", [&b.id])?;
            c.execute("DELETE FROM chats WHERE id = ?1", [&b.chat_id])
        })?;
        Ok(())
    }

    // ---- chats ----
    pub fn chats(&self) -> RpcResult<Vec<Chat>> {
        self.with(|c| {
            let mut chats =
                list(c, "SELECT id, kind, title, created_at FROM chats ORDER BY created_at", [], |r| {
                    Ok(Chat {
                        id: r.get(0)?,
                        kind: ed(r.get(1)?)?,
                        title: r.get(2)?,
                        bot_ids: vec![],
                        created_at: r.get(3)?,
                    })
                })?;
            for chat in &mut chats {
                chat.bot_ids = list(
                    c,
                    "SELECT bot_id FROM chat_members WHERE chat_id = ?1 ORDER BY position, rowid",
                    [&chat.id],
                    |r| r.get(0),
                )?;
            }
            Ok(chats)
        })
    }
    pub fn chat(&self, id: &str) -> RpcResult<Chat> {
        self.chats()?.into_iter().find(|c| c.id == id).ok_or_else(|| RpcErr::not_found("chat"))
    }
    /// Make sure a chat row exists (for chats that are not a bot's or a group's).
    pub fn ensure_chat(&self, id: &str, kind: &ChatKind, title: &str, now: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO chats (id, kind, title, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, es(kind), title, now],
            )
        })?;
        Ok(())
    }
    pub fn insert_group(&self, chat: &Chat) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO chats (id, kind, title, created_at) VALUES (?1, 'group', ?2, ?3)",
                params![chat.id, chat.title, chat.created_at],
            )?;
            for (i, bot) in chat.bot_ids.iter().enumerate() {
                c.execute(
                    "INSERT INTO chat_members (chat_id, bot_id, position, joined_at) VALUES (?1, ?2, ?3, ?4)",
                    params![chat.id, bot, i as i64, chat.created_at],
                )?;
            }
            Ok(())
        })
    }
    /// Rename a group and replace its members. A member already there keeps when it joined; a
    /// new one joins `now`.
    pub fn save_group(&self, chat: &Chat, now: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute("UPDATE chats SET title = ?2 WHERE id = ?1", params![chat.id, chat.title])?;
            let joined: std::collections::HashMap<String, i64> =
                list(c, "SELECT bot_id, joined_at FROM chat_members WHERE chat_id = ?1", [&chat.id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .into_iter()
                .collect();
            c.execute("DELETE FROM chat_members WHERE chat_id = ?1", [&chat.id])?;
            for (i, bot) in chat.bot_ids.iter().enumerate() {
                c.execute(
                    "INSERT INTO chat_members (chat_id, bot_id, position, joined_at) VALUES (?1, ?2, ?3, ?4)",
                    params![chat.id, bot, i as i64, joined.get(bot).copied().unwrap_or(now)],
                )?;
            }
            Ok(())
        })
    }
    pub fn delete_chat(&self, id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM chats WHERE id = ?1", [id]))?;
        Ok(())
    }

    // ---- messages ----
    /// Insert a message at the end of its chat; fills in `seq`.
    pub fn insert_message(&self, m: &mut Message) -> RpcResult<()> {
        self.with(|c| {
            m.seq = c.query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE chat_id = ?1",
                [&m.chat_id],
                |r| r.get(0),
            )?;
            c.execute(
                &format!("INSERT INTO messages ({MSG_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"),
                params![
                    m.id,
                    m.chat_id,
                    m.seq,
                    es(&m.role),
                    m.bot_id,
                    js(&m.blocks),
                    es(&m.status),
                    m.created_at
                ],
            )?;
            Ok(())
        })
    }
    pub fn save_message(&self, m: &Message) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE messages SET blocks = ?2, status = ?3 WHERE id = ?1",
                params![m.id, js(&m.blocks), es(&m.status)],
            )
        })?;
        Ok(())
    }
    pub fn message(&self, id: &str) -> RpcResult<Message> {
        self.with(|c| {
            c.query_row(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"), [id], msg_row).optional()
        })?
        .ok_or_else(|| RpcErr::not_found("message"))
    }
    /// Up to `limit` messages before `before_seq` (or the newest), oldest first.
    pub fn messages(&self, chat_id: &str, before_seq: Option<i64>, limit: i64) -> RpcResult<Vec<Message>> {
        let mut rows = self.with(|c| {
            list(
                c,
                &format!(
                    "SELECT {MSG_COLS} FROM messages WHERE chat_id = ?1 AND seq < ?2 AND archived_at IS NULL \
                     ORDER BY seq DESC LIMIT ?3"
                ),
                params![chat_id, before_seq.unwrap_or(i64::MAX), limit],
                msg_row,
            )
        })?;
        rows.reverse();
        Ok(rows)
    }
    /// Archived messages (cleared from the chat), like `messages`.
    pub fn archived_messages(
        &self,
        chat_id: &str,
        before_seq: Option<i64>,
        limit: i64,
    ) -> RpcResult<Vec<Message>> {
        let mut rows = self.with(|c| {
            list(
                c,
                &format!(
                    "SELECT {MSG_COLS} FROM messages WHERE chat_id = ?1 AND seq < ?2 AND archived_at IS NOT NULL \
                     ORDER BY seq DESC LIMIT ?3"
                ),
                params![chat_id, before_seq.unwrap_or(i64::MAX), limit],
                msg_row,
            )
        })?;
        rows.reverse();
        Ok(rows)
    }
    /// Mark one message archived (a turn nobody sees).
    pub fn archive_message(&self, id: &str, now: i64) -> RpcResult<()> {
        self.with(|c| c.execute("UPDATE messages SET archived_at = ?2 WHERE id = ?1", params![id, now]))?;
        Ok(())
    }
    pub fn delete_message(&self, id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM messages WHERE id = ?1", [id]))?;
        Ok(())
    }
    /// Archive a chat's live messages up to `max_seq` and index them for search. `who` names
    /// a message's author. Returns how many were archived.
    pub fn archive_chat(
        &self,
        chat_id: &str,
        max_seq: i64,
        now: i64,
        who: &dyn Fn(&Message) -> String,
    ) -> RpcResult<u32> {
        let msgs = self.with(|c| {
            list(
                c,
                &format!(
                    "SELECT {MSG_COLS} FROM messages WHERE chat_id = ?1 AND seq <= ?2 AND archived_at IS NULL ORDER BY seq"
                ),
                params![chat_id, max_seq],
                msg_row,
            )
        })?;
        let rows: Vec<(String, String, String, i64)> = msgs
            .iter()
            .map(|m| (m.id.clone(), crate::turns::message_text(&m.blocks), who(m), m.created_at))
            .collect();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for (id, text, who, at) in &rows {
                tx.execute("UPDATE messages SET archived_at = ?2 WHERE id = ?1", params![id, now])?;
                if !text.trim().is_empty() {
                    tx.execute(
                        "INSERT INTO archive_fts (text, who, message_id, chat_id, at) VALUES (?1,?2,?3,?4,?5)",
                        params![text, who, id, chat_id, at],
                    )?;
                }
            }
            tx.commit()
        })?;
        Ok(rows.len() as u32)
    }
    /// Search archived messages of the chats a bot is in, from when it joined (a group's archive
    /// from before a bot was added is not its to read). `(chat_id, at, who, snippet)`.
    pub fn search_archive(
        &self,
        bot_id: &str,
        query: &str,
        limit: i64,
    ) -> RpcResult<Vec<(String, i64, String, String)>> {
        self.with(|c| {
            list(
                c,
                "SELECT chat_id, at, who, snippet(archive_fts, 0, '**', '**', '…', 16) FROM archive_fts \
                 WHERE archive_fts MATCH ?1 AND at >= (SELECT joined_at FROM chat_members m \
                 WHERE m.chat_id = archive_fts.chat_id AND m.bot_id = ?2) \
                 ORDER BY rank LIMIT ?3",
                params![query, bot_id, limit],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
        })
    }
    /// Every message with at least one image block, oldest first.
    pub fn messages_with_images(&self) -> RpcResult<Vec<Message>> {
        self.with(|c| {
            list(
                c,
                &format!(
                    "SELECT {MSG_COLS} FROM messages WHERE blocks LIKE '%\"type\":\"image\"%' ORDER BY chat_id, seq"
                ),
                [],
                msg_row,
            )
        })
    }
    // ---- read state ----
    /// Finished bot messages after the last one the owner has seen. The owner's own words and
    /// Bosun's dividers never count; a reply still streaming counts once it is done.
    pub fn unread(&self, chat_id: &str) -> RpcResult<u32> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM messages WHERE chat_id = ?1 AND role = 'bot' AND status != 'streaming' \
                 AND archived_at IS NULL \
                 AND seq > COALESCE((SELECT seq FROM chat_reads WHERE chat_id = ?1), 0)",
                [chat_id],
                |r| r.get(0),
            )
        })
    }
    /// The owner has seen the chat up to `seq` (its last message when `None`). Never moves back.
    /// True when something changed.
    pub fn mark_read(&self, chat_id: &str, seq: Option<i64>) -> RpcResult<bool> {
        self.with(|c| {
            // Never past what is finished: a reply still being written is not read yet, and a
            // client cannot mark messages that do not exist.
            // The owner's messages queued behind a streaming reply come after it: stop below it.
            let done: i64 = c.query_row(
                "SELECT COALESCE((SELECT MIN(seq) - 1 FROM messages WHERE chat_id = ?1 AND status = 'streaming'), \
                 (SELECT MAX(seq) FROM messages WHERE chat_id = ?1), 0)",
                [chat_id],
                |r| r.get(0),
            )?;
            let seq = seq.map_or(done, |s| s.min(done));
            c.execute(
                "INSERT INTO chat_reads (chat_id, seq) VALUES (?1, ?2) \
                 ON CONFLICT(chat_id) DO UPDATE SET seq = ?2 WHERE seq < ?2",
                params![chat_id, seq],
            )
            .map(|n| n > 0)
        })
    }
    /// An owner's message marked not sent goes back to sent. True only for the call that changed it.
    pub fn mark_resent(&self, id: &str) -> RpcResult<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE messages SET status = 'done' WHERE id = ?1 AND role = 'user' AND status = 'error'",
                [id],
            )
            .map(|n| n == 1)
        })
    }
    /// Make the chat's last bot reply unread again. True when something changed.
    pub fn mark_unread(&self, chat_id: &str) -> RpcResult<bool> {
        self.with(|c| {
            let last: Option<i64> = c.query_row(
                "SELECT MAX(seq) FROM messages WHERE chat_id = ?1 AND role = 'bot' AND status != 'streaming' \
                 AND archived_at IS NULL",
                [chat_id],
                |r| r.get(0),
            )?;
            let Some(last) = last else { return Ok(false) };
            c.execute(
                "INSERT INTO chat_reads (chat_id, seq) VALUES (?1, ?2) \
                 ON CONFLICT(chat_id) DO UPDATE SET seq = ?2 WHERE seq > ?2",
                params![chat_id, last - 1],
            )
            .map(|n| n > 0)
        })
    }
    pub fn last_message(&self, chat_id: &str) -> RpcResult<Option<Message>> {
        Ok(self.messages(chat_id, None, 1)?.pop())
    }
    /// Messages left "streaming" by a daemon that stopped mid-turn become errors.
    pub fn close_stale_messages(&self) -> RpcResult<()> {
        let stale = self.with(|c| {
            list(c, &format!("SELECT {MSG_COLS} FROM messages WHERE status = 'streaming'"), [], msg_row)
        })?;
        for mut m in stale {
            m.status = MessageStatus::Error;
            // Waiting for a usage limit is not something the next start picks up again.
            let waited: Option<Option<i64>> = self.with(|c| {
                c.query_row(
                    "SELECT payload FROM cards WHERE message_id = ?1 AND kind = 'limit' AND status != 'answered' \
                     ORDER BY created_at DESC LIMIT 1",
                    [&m.id],
                    |r| r.get::<_, String>(0),
                )
                .optional()
            })?
            .map(|p| serde_json::from_str::<serde_json::Value>(&p).ok().and_then(|v| v["resets_at"].as_i64()));
            let message = match waited {
                Some(resets_at) => limit_interrupted(resets_at),
                None => "Interrupted: the daemon stopped during this turn.".into(),
            };
            m.blocks.push(Block::Error { message });
            self.save_message(&m)?;
        }
        Ok(())
    }

    // ---- sessions ----
    pub fn session(&self, chat: &str, bot: &str, harness: &str, account: &str) -> RpcResult<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT session_id FROM sessions WHERE chat_id=?1 AND bot_id=?2 AND harness=?3 AND account=?4",
                [chat, bot, harness, account],
                |r| r.get(0),
            )
            .optional()
        })
    }
    pub fn set_session(
        &self,
        chat: &str,
        bot: &str,
        harness: &str,
        account: &str,
        sid: &str,
    ) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO sessions (chat_id, bot_id, harness, account, session_id) VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(chat_id, bot_id, harness, account) DO UPDATE SET session_id = ?5",
                [chat, bot, harness, account, sid],
            )
        })?;
        Ok(())
    }

    /// A session with the memory it started with and was last told, as stored (JSON).
    pub fn session_memory(
        &self,
        chat: &str,
        bot: &str,
        harness: &str,
        account: &str,
    ) -> RpcResult<Option<SessionMemory>> {
        self.with(|c| {
            c.query_row(
                "SELECT session_id, memory_seen, memory_told FROM sessions \
                 WHERE chat_id=?1 AND bot_id=?2 AND harness=?3 AND account=?4",
                [chat, bot, harness, account],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })
    }
    /// Store a session id. A new session (another id) starts with `seen` as its memory.
    pub fn set_session_seen(
        &self,
        chat: &str,
        bot: &str,
        harness: &str,
        account: &str,
        sid: &str,
        seen: &str,
    ) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO sessions (chat_id, bot_id, harness, account, session_id, memory_seen, memory_told)
                 VALUES (?1,?2,?3,?4,?5,?6,?6)
                 ON CONFLICT(chat_id, bot_id, harness, account) DO UPDATE SET
                   memory_seen = CASE WHEN session_id = excluded.session_id AND memory_seen IS NOT NULL
                                      THEN memory_seen ELSE excluded.memory_seen END,
                   memory_told = CASE WHEN session_id = excluded.session_id AND memory_told IS NOT NULL
                                      THEN memory_told ELSE excluded.memory_told END,
                   session_id = excluded.session_id",
                [chat, bot, harness, account, sid, seen],
            )
        })?;
        Ok(())
    }
    /// Replace the memory a session started with (an older one filled in once).
    pub fn set_memory_seen(
        &self,
        chat: &str,
        bot: &str,
        harness: &str,
        account: &str,
        seen: &str,
    ) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE sessions SET memory_seen = ?5 WHERE chat_id=?1 AND bot_id=?2 AND harness=?3 AND account=?4",
                [chat, bot, harness, account, seen],
            )
        })?;
        Ok(())
    }
    pub fn set_memory_told(
        &self,
        chat: &str,
        bot: &str,
        harness: &str,
        account: &str,
        told: &str,
    ) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE sessions SET memory_told = ?5 WHERE chat_id=?1 AND bot_id=?2 AND harness=?3 AND account=?4",
                [chat, bot, harness, account, told],
            )
        })?;
        Ok(())
    }
    /// How many sessions a bot has in a chat (any agent or account).
    pub fn session_count(&self, chat: &str, bot: &str) -> RpcResult<i64> {
        self.with(|c| {
            c.query_row("SELECT COUNT(*) FROM sessions WHERE chat_id=?1 AND bot_id=?2", [chat, bot], |r| {
                r.get(0)
            })
        })
    }
    pub fn drop_sessions(&self, chat: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM sessions WHERE chat_id = ?1", [chat]))?;
        Ok(())
    }

    // ---- memory history ----
    pub fn memory_versions(&self, owner: &str) -> RpcResult<Vec<bosun_proto::MemoryVersion>> {
        self.with(|c| {
            list(
                c,
                "SELECT id, at, source, text FROM memory_versions WHERE owner = ?1 ORDER BY id DESC",
                [owner],
                |r| {
                    Ok(bosun_proto::MemoryVersion {
                        id: r.get(0)?,
                        at: r.get(1)?,
                        source: r.get(2)?,
                        text: r.get(3)?,
                    })
                },
            )
        })
    }
    /// Save a version and keep the newest `keep`.
    pub fn add_memory_version(
        &self,
        owner: &str,
        at: i64,
        source: &str,
        text: &str,
        keep: i64,
    ) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO memory_versions (owner, at, source, text) VALUES (?1,?2,?3,?4)",
                params![owner, at, source, text],
            )?;
            c.execute(
                "DELETE FROM memory_versions WHERE owner = ?1 AND id NOT IN \
                 (SELECT id FROM memory_versions WHERE owner = ?1 ORDER BY id DESC LIMIT ?2)",
                params![owner, keep],
            )
        })?;
        Ok(())
    }

    // ---- cards ----
    pub fn insert_card(&self, card: &Card) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                &format!("INSERT INTO cards ({CARD_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"),
                params![
                    card.id,
                    card.chat_id,
                    card.message_id,
                    card.bot_id,
                    card.kind,
                    js(&card.payload),
                    card.status,
                    card.answer,
                    card.created_at,
                    card.expires_at
                ],
            )
        })?;
        Ok(())
    }
    pub fn card(&self, id: &str) -> RpcResult<Card> {
        self.with(|c| {
            c.query_row(&format!("SELECT {CARD_COLS} FROM cards WHERE id = ?1"), [id], card_row).optional()
        })?
        .ok_or_else(|| RpcErr::not_found("card"))
    }
    pub fn pending_cards(&self) -> RpcResult<Vec<Card>> {
        self.with(|c| {
            list(c, &format!("SELECT {CARD_COLS} FROM cards WHERE status = 'pending'"), [], card_row)
        })
    }
    /// Close a card with the owner's answer, if it still waits. Two answers that arrive together
    /// cannot both win: the second finds it closed.
    pub fn answer_card(&self, id: &str, answer: &str) -> RpcResult<()> {
        let changed = self.with(|c| {
            c.execute(
                "UPDATE cards SET status = 'answered', answer = ?2 WHERE id = ?1 AND status = 'pending'",
                [id, answer],
            )
        })?;
        if changed == 0 {
            return Err(RpcErr::refused("this card is already answered"));
        }
        Ok(())
    }

    /// Close a card nobody answered, if it still waits. `false`: an answer got there first.
    pub fn close_card(&self, id: &str, status: &str, answer: &str) -> RpcResult<bool> {
        let changed = self.with(|c| {
            c.execute(
                "UPDATE cards SET status = ?2, answer = ?3 WHERE id = ?1 AND status = 'pending'",
                [id, status, answer],
            )
        })?;
        Ok(changed > 0)
    }

    pub fn pending_cards_for(&self, bot_id: &str) -> RpcResult<i64> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM cards WHERE status = 'pending' AND bot_id = ?1",
                [bot_id],
                |r| r.get(0),
            )
        })
    }

    // ---- sandboxes ----
    pub fn sandboxes(&self) -> RpcResult<Vec<Sandbox>> {
        self.with(|c| {
            list(
                c,
                "SELECT id, bot_id, provider, status, created_at, last_used_at, container FROM sandboxes ORDER BY created_at",
                [],
                |r| {
                    let bot_id: String = r.get(1)?;
                    let computer: String = r.get(6)?;
                    // A bot's own shell is named after the bot; anything else is the team's.
                    let private = computer == format!("bosun-{}", bot_id.replace('_', "-"));
                    Ok(Sandbox {
                        id: r.get(0)?,
                        bot_id,
                        provider: r.get(2)?,
                        status: r.get(3)?,
                        created_at: r.get(4)?,
                        last_used_at: r.get(5)?,
                        computer,
                        mode: if private { "private" } else { "team" }.into(),
                        controlled: false,
                    })
                },
            )
        })
    }
    pub fn sandbox_for(&self, bot_id: &str) -> RpcResult<Option<Sandbox>> {
        Ok(self.sandboxes()?.into_iter().find(|s| s.bot_id == bot_id))
    }
    pub fn save_sandbox(&self, s: &Sandbox) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO sandboxes (id, bot_id, provider, container, status, created_at, last_used_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(bot_id) DO UPDATE SET status = excluded.status, last_used_at = excluded.last_used_at",
                params![s.id, s.bot_id, s.provider, s.computer, s.status, s.created_at, s.last_used_at],
            )
        })?;
        Ok(())
    }
    pub fn touch_sandbox(&self, bot_id: &str, now: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute("UPDATE sandboxes SET last_used_at = ?2 WHERE bot_id = ?1", params![bot_id, now])
        })?;
        Ok(())
    }
    pub fn delete_sandbox(&self, bot_id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM sandboxes WHERE bot_id = ?1", [bot_id]))?;
        Ok(())
    }

    // ---- vault ----
    pub fn vault_rows(&self) -> RpcResult<Vec<crate::vault::VaultRow>> {
        self.with(|c| {
            list(
                c,
                "SELECT id, kind, name, origin, username, detail, created_at, secret FROM vault_entries ORDER BY name",
                [],
                |r| {
                    Ok(crate::vault::VaultRow {
                        entry: VaultEntry {
                            id: r.get(0)?,
                            kind: r.get(1)?,
                            name: r.get(2)?,
                            origin: r.get(3)?,
                            username: r.get(4)?,
                            detail: r.get(5)?,
                            created_at: r.get(6)?,
                        },
                        sealed: r.get(7)?,
                    })
                },
            )
        })
    }
    pub fn insert_vault(&self, row: &crate::vault::VaultRow) -> RpcResult<()> {
        let e = &row.entry;
        self.with(|c| {
            c.execute(
                "INSERT INTO vault_entries (id, kind, name, origin, username, detail, created_at, secret)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![e.id, e.kind, e.name, e.origin, e.username, e.detail, e.created_at, row.sealed],
            )
        })?;
        Ok(())
    }
    /// Replace an entry's sealed secret and its safe note.
    pub fn update_vault_secret(&self, id: &str, detail: &str, sealed: &[u8]) -> RpcResult<()> {
        let n = self.with(|c| {
            c.execute(
                "UPDATE vault_entries SET detail = ?2, secret = ?3 WHERE id = ?1",
                params![id, detail, sealed],
            )
        })?;
        if n == 0 {
            return Err(RpcErr::not_found("vault entry"));
        }
        Ok(())
    }
    pub fn delete_vault(&self, id: &str) -> RpcResult<()> {
        let n = self.with(|c| c.execute("DELETE FROM vault_entries WHERE id = ?1", [id]))?;
        if n == 0 {
            return Err(RpcErr::not_found("vault entry"));
        }
        Ok(())
    }

    // ---- approval rules ----
    /// `Some("allow")`, `Some("block")` or `None` for a tool.
    pub fn approval_rule(&self, bot_id: &str, tool: &str) -> RpcResult<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT rule FROM approval_rules WHERE bot_id = ?1 AND tool = ?2",
                [bot_id, tool],
                |r| r.get(0),
            )
            .optional()
        })
    }
    pub fn set_approval_rule(&self, bot_id: &str, tool: &str, rule: &str, now: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO approval_rules (bot_id, tool, rule, created_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(bot_id, tool) DO UPDATE SET rule = ?3",
                params![bot_id, tool, rule, now],
            )
        })?;
        Ok(())
    }
    pub fn remove_approval_rule(&self, bot_id: &str, tool: &str) -> RpcResult<()> {
        self.with(|c| {
            c.execute("DELETE FROM approval_rules WHERE bot_id = ?1 AND tool = ?2", [bot_id, tool])
        })?;
        Ok(())
    }
    pub fn approval_rules(&self, bot_id: &str) -> RpcResult<Vec<(String, String)>> {
        self.with(|c| {
            list(c, "SELECT tool, rule FROM approval_rules WHERE bot_id = ?1 ORDER BY tool", [bot_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
        })
    }

    // ---- items ----
    pub fn items(&self, bot_id: Option<&str>) -> RpcResult<Vec<Item>> {
        self.with(|c| match bot_id {
            Some(b) => list(
                c,
                &format!("SELECT {ITEM_COLS} FROM items WHERE bot_id = ?1 ORDER BY created_at"),
                [b],
                item_row,
            ),
            None => list(c, &format!("SELECT {ITEM_COLS} FROM items ORDER BY created_at"), [], item_row),
        })
    }
    pub fn item(&self, id: &str) -> RpcResult<Item> {
        self.with(|c| {
            c.query_row(&format!("SELECT {ITEM_COLS} FROM items WHERE id = ?1"), [id], item_row).optional()
        })?
        .ok_or_else(|| RpcErr::not_found("item"))
    }
    pub fn insert_item(&self, i: &Item) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                &format!("INSERT INTO items ({ITEM_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"),
                params![
                    i.id,
                    i.bot_id,
                    i.title,
                    i.body,
                    es(&i.status),
                    js(&i.comments),
                    i.created_at,
                    i.updated_at
                ],
            )
        })?;
        Ok(())
    }
    pub fn save_item(&self, i: &Item) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE items SET title=?2, body=?3, status=?4, comments=?5, updated_at=?6 WHERE id=?1",
                params![i.id, i.title, i.body, es(&i.status), js(&i.comments), i.updated_at],
            )
        })?;
        Ok(())
    }
    /// Give an item to another bot.
    pub fn move_item(&self, id: &str, bot_id: &str, now: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute("UPDATE items SET bot_id = ?2, updated_at = ?3 WHERE id = ?1", params![id, bot_id, now])
        })?;
        Ok(())
    }
    pub fn delete_item(&self, id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM items WHERE id = ?1", [id]))?;
        Ok(())
    }

    // ---- routines and runs ----
    pub fn routines(&self, bot_id: Option<&str>) -> RpcResult<Vec<Routine>> {
        self.with(|c| match bot_id {
            Some(b) => list(
                c,
                &format!("SELECT {ROUTINE_COLS} FROM routines WHERE bot_id = ?1 ORDER BY created_at"),
                [b],
                routine_row,
            ),
            None => {
                list(c, &format!("SELECT {ROUTINE_COLS} FROM routines ORDER BY created_at"), [], routine_row)
            }
        })
    }
    pub fn routine(&self, id: &str) -> RpcResult<Routine> {
        self.with(|c| {
            c.query_row(&format!("SELECT {ROUTINE_COLS} FROM routines WHERE id = ?1"), [id], routine_row)
                .optional()
        })?
        .ok_or_else(|| RpcErr::not_found("routine"))
    }
    pub fn insert_routine(&self, r: &Routine) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                &format!("INSERT INTO routines ({ROUTINE_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)"),
                params![
                    r.id,
                    r.bot_id,
                    r.name,
                    r.prompt,
                    js(&r.triggers),
                    js(&r.filters),
                    r.active,
                    r.timezone,
                    r.in_chat,
                    r.remember_items,
                    r.next_run_at,
                    r.last_run_at,
                    r.created_at,
                    r.approval_mode.as_ref().map(es)
                ],
            )
        })?;
        Ok(())
    }
    pub fn save_routine(&self, r: &Routine) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE routines SET name=?2, prompt=?3, triggers=?4, filters=?5, active=?6, timezone=?7,
                 in_chat=?8, remember_items=?9, next_run_at=?10, last_run_at=?11, approval_mode=?12 WHERE id=?1",
                params![
                    r.id,
                    r.name,
                    r.prompt,
                    js(&r.triggers),
                    js(&r.filters),
                    r.active,
                    r.timezone,
                    r.in_chat,
                    r.remember_items,
                    r.next_run_at,
                    r.last_run_at,
                    r.approval_mode.as_ref().map(es)
                ],
            )
        })?;
        Ok(())
    }
    pub fn delete_routine(&self, id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM routines WHERE id = ?1", [id]))?;
        Ok(())
    }
    /// Free-form state a routine keeps between runs (watch hashes, seen GitHub ids, remembered items).
    pub fn routine_state(&self, id: &str) -> RpcResult<serde_json::Value> {
        self.with(|c| c.query_row("SELECT state FROM routines WHERE id = ?1", [id], |r| jd(r.get(0)?)))
    }
    pub fn set_routine_state(&self, id: &str, state: &serde_json::Value) -> RpcResult<()> {
        self.with(|c| c.execute("UPDATE routines SET state = ?2 WHERE id = ?1", params![id, js(state)]))?;
        Ok(())
    }
    pub fn runs(&self, routine_id: Option<&str>, limit: i64) -> RpcResult<Vec<Run>> {
        self.with(|c| match routine_id {
            Some(r) => list(
                c,
                &format!("SELECT {RUN_COLS} FROM runs WHERE routine_id = ?1 ORDER BY started_at DESC, rowid DESC LIMIT ?2"),
                params![r, limit],
                run_row,
            ),
            None => list(
                c,
                &format!("SELECT {RUN_COLS} FROM runs ORDER BY started_at DESC, rowid DESC LIMIT ?1"),
                [limit],
                run_row,
            ),
        })
    }
    pub fn insert_run(&self, r: &Run) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                &format!("INSERT INTO runs ({RUN_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)"),
                params![
                    r.id,
                    r.routine_id,
                    r.bot_id,
                    r.trigger,
                    r.status,
                    r.summary,
                    r.test,
                    r.started_at,
                    r.finished_at
                ],
            )
        })?;
        Ok(())
    }
    pub fn finish_run(&self, id: &str, status: &str, summary: &str, now: i64) -> RpcResult<()> {
        self.with(|c| {
            c.execute(
                "UPDATE runs SET status = ?2, summary = ?3, finished_at = ?4 WHERE id = ?1",
                params![id, status, summary, now],
            )
        })?;
        Ok(())
    }

    // ---- workers ----
    pub fn workers(&self, bot_id: Option<&str>) -> RpcResult<Vec<WorkerRow>> {
        self.with(|c| match bot_id {
            Some(b) => list(
                c,
                &format!("SELECT {WORKER_COLS} FROM workers WHERE bot_id = ?1 ORDER BY created_at"),
                [b],
                worker_row,
            ),
            None => {
                list(c, &format!("SELECT {WORKER_COLS} FROM workers ORDER BY created_at"), [], worker_row)
            }
        })
    }
    pub fn worker(&self, id: &str) -> RpcResult<WorkerRow> {
        self.with(|c| {
            c.query_row(&format!("SELECT {WORKER_COLS} FROM workers WHERE id = ?1"), [id], worker_row)
                .optional()
        })?
        .ok_or_else(|| RpcErr::not_found("worker"))
    }
    pub fn worker_by_hook(&self, token: &str) -> RpcResult<WorkerRow> {
        self.with(|c| {
            c.query_row(
                &format!("SELECT {WORKER_COLS} FROM workers WHERE hook_token = ?1"),
                [token],
                worker_row,
            )
            .optional()
        })?
        .ok_or_else(|| RpcErr::not_found("worker"))
    }
    pub fn insert_worker(&self, r: &WorkerRow) -> RpcResult<()> {
        let w = &r.w;
        self.with(|c| {
            c.execute(
                &format!(
                    "INSERT INTO workers ({WORKER_COLS}) VALUES \
                     (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)"
                ),
                params![
                    w.id,
                    w.bot_id,
                    w.project_id,
                    w.name,
                    w.branch,
                    w.worktree,
                    w.harness,
                    w.status,
                    w.status_line,
                    w.summary,
                    w.term_id,
                    w.pr_url,
                    w.created_at,
                    w.finished_at,
                    r.repo,
                    r.mode,
                    r.pr_state,
                    r.chat_id,
                    r.message_id,
                    r.hook_token,
                    w.task
                ],
            )
        })?;
        Ok(())
    }
    pub fn save_worker(&self, r: &WorkerRow) -> RpcResult<()> {
        let w = &r.w;
        self.with(|c| {
            c.execute(
                "UPDATE workers SET status = ?2, status_line = ?3, summary = ?4, term_id = ?5, pr_url = ?6, \
                 finished_at = ?7, pr_state = ?8 WHERE id = ?1",
                params![
                    w.id,
                    w.status,
                    w.status_line,
                    w.summary,
                    w.term_id,
                    w.pr_url,
                    w.finished_at,
                    r.pr_state
                ],
            )
        })?;
        Ok(())
    }
    pub fn delete_worker(&self, id: &str) -> RpcResult<()> {
        self.with(|c| c.execute("DELETE FROM workers WHERE id = ?1", [id]))?;
        Ok(())
    }
}
