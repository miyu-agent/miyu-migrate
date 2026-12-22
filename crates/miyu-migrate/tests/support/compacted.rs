//! 一个在旧版里压缩过的本机会话（带子代理、附件、溢出、被挤出的轮），连同一个 QQ 群的会话，和把它迁进去、接着说、翻看的几样。

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use miyu_migrate::core::Core;
use miyu_migrate::run::{self, Plan, RunError};
use miyu_migrate::sessions::ids;
use miyu_session::testkit::Script;

use super::{Fresh, logged, png};

/// 几个会话的创建时刻。
pub const AT: &str = "2026-09-25T07:00:00+00:00";

/// 一轮：编号、会话、序号、第几分钟说的、压进摘要了没有、是不是摘要行、回复、工具流。
struct Row<'a> {
    id: &'a str,
    session: &'a str,
    seq: i64,
    minute: u32,
    hidden: bool,
    summary: bool,
    status: &'a str,
    reply: &'a str,
    flow: Option<Value>,
}

impl Default for Row<'_> {
    fn default() -> Self {
        Row {
            id: "",
            session: "sess_main",
            seq: 0,
            minute: 0,
            hidden: false,
            summary: false,
            status: "completed",
            reply: "",
            flow: None,
        }
    }
}

/// 旧根：本机会话 `sess_main` 在旧版里压缩过两次、挤出过一轮，留着三轮，压缩以后又说了一轮；它派过两个子代理，一个在压进摘要的
/// 轮里，一个在留着的轮里。另有一个 QQ 群的会话 `sess_qq`。`work` 是最后干活的目录。
pub fn old_root(work: &Path) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".home-layout-v1"), "owner\n").unwrap();
    std::fs::create_dir_all(dir.path().join("home/owner")).unwrap();
    let db = Connection::open(dir.path().join("home/owner/conversation.db")).unwrap();
    db.execute_batch(
        "PRAGMA user_version = 40;
         CREATE TABLE sessions (session_id TEXT PRIMARY KEY, persona TEXT NOT NULL, name TEXT NOT NULL,
             kind TEXT NOT NULL DEFAULT 'user', parent_session_id TEXT, created_at TEXT NOT NULL,
             updated_at TEXT NOT NULL, owner TEXT NOT NULL DEFAULT '', depth INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE turns (turn_id TEXT PRIMARY KEY, session_id TEXT NOT NULL, seq INTEGER NOT NULL,
             user_content TEXT NOT NULL, display_content TEXT NOT NULL DEFAULT '', user_timestamp TEXT NOT NULL,
             assistant_content TEXT NOT NULL, status TEXT NOT NULL, hidden INTEGER NOT NULL DEFAULT 0,
             is_summary INTEGER NOT NULL DEFAULT 0, tool_flow TEXT, workspace TEXT);
         CREATE TABLE user_attachments (attachment_id TEXT PRIMARY KEY, session_id TEXT NOT NULL, turn_id TEXT,
             file_name TEXT NOT NULL, mime TEXT NOT NULL, kind TEXT NOT NULL, data BLOB, created_at TEXT NOT NULL);
         CREATE TABLE image_assets (asset_id TEXT PRIMARY KEY, turn_id TEXT NOT NULL, tool_id TEXT, mime TEXT NOT NULL,
             data BLOB NOT NULL, created_at TEXT NOT NULL);
         CREATE TABLE platform_session_bindings (platform TEXT NOT NULL, account_id TEXT NOT NULL,
             conversation_kind TEXT NOT NULL, conversation_id TEXT NOT NULL, persona TEXT NOT NULL,
             session_id TEXT NOT NULL UNIQUE);
         INSERT INTO platform_session_bindings VALUES ('onebot', '999', 'group', '555', '', 'sess_qq');",
    )
    .unwrap();
    for (id, kind, parent, depth) in [
        ("sess_main", "user", None, 0),
        ("sess_kid", "subagent", Some("sess_main"), 1),
        ("sess_kid2", "subagent", Some("sess_main"), 1),
        ("sess_qq", "user", None, 0),
    ] {
        db.execute(
            "INSERT INTO sessions VALUES (?1, '', '', ?2, ?3, ?4, ?4, '', ?5)",
            params![id, kind, parent, AT, depth],
        )
        .unwrap();
    }
    let spawn = |child: &str, title: &str| {
        json!([{"assistant_content": "派一个", "calls": [
            {"id": "call_s", "name": "subagent", "arguments": json!({"description": title, "prompt": "去查"}).to_string(),
             "output": "查到了", "child_session_id": child}
        ]}])
    };
    let rows = [
        Row {
            id: "turn_1",
            seq: 1,
            minute: 1,
            hidden: true,
            reply: "一答",
            flow: Some(spawn("sess_kid", "查第一件")),
            ..Row::default()
        },
        Row {
            id: "summary_old",
            seq: 2,
            minute: 2,
            hidden: true,
            summary: true,
            reply: "作废的摘要",
            ..Row::default()
        },
        Row {
            id: "turn_2",
            seq: 3,
            minute: 3,
            hidden: true,
            reply: "二答",
            ..Row::default()
        },
        Row {
            id: "turn_3",
            seq: 4,
            minute: 4,
            reply: "三答",
            flow: Some(json!([
                {"assistant_content": "\n", "assistant_reasoning": "想一想", "calls": [
                    {"id": "call_x", "name": "notes.read", "arguments": "\"{\\\"path\\\":\\\"a\\\"}\"", "output": "读到的"},
                    {"id": "call_y", "name": "shell", "arguments": "{\"command\":\"tr", "output": ""}
                ]},
                spawn("sess_kid2", "查第二件")[0]
            ])),
            ..Row::default()
        },
        Row {
            id: "turn_4",
            seq: 5,
            minute: 5,
            status: "interrupted",
            reply: "说到一半",
            ..Row::default()
        },
        Row {
            id: "summary_new",
            seq: 6,
            minute: 6,
            summary: true,
            reply: "前面说过的都在这里",
            ..Row::default()
        },
        Row {
            id: "turn_5",
            seq: 7,
            minute: 7,
            reply: "五答",
            ..Row::default()
        },
        Row {
            id: "turn_k",
            session: "sess_kid",
            seq: 1,
            minute: 1,
            reply: "子代理答",
            ..Row::default()
        },
        Row {
            id: "turn_k2",
            session: "sess_kid2",
            seq: 1,
            minute: 4,
            reply: "子代理又答",
            ..Row::default()
        },
        Row {
            id: "turn_q",
            session: "sess_qq",
            seq: 1,
            minute: 5,
            reply: "群里的答",
            ..Row::default()
        },
    ];
    for row in rows {
        db.execute(
            "INSERT INTO turns VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                row.id,
                row.session,
                row.seq,
                format!("{} 说（模型看的）", row.id),
                format!("{} 说", row.id),
                format!("2026-09-25T07:{:02}:00+00:00", row.minute),
                row.reply,
                row.status,
                row.hidden,
                row.summary,
                row.flow.map(|flow| flow.to_string()),
                work.to_str(),
            ],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO user_attachments VALUES ('att_a', 'sess_main', 'turn_3', '清单.txt', 'text/plain', 'text', ?1, ?2)",
        params!["附件的字".as_bytes(), AT],
    )
    .unwrap();
    db.execute(
        "INSERT INTO image_assets VALUES ('img_1', 'turn_3', 'call_x', 'image/png', ?1, ?2)",
        params![png(), AT],
    )
    .unwrap();
    let spill = dir.path().join("state/spill/sess_main");
    std::fs::create_dir_all(&spill).unwrap();
    std::fs::write(spill.join("turn_3-call_x-notes.txt"), "很长的全文").unwrap();
    let evicted = dir.path().join("state/personas/default/memory");
    std::fs::create_dir_all(&evicted).unwrap();
    let evicted = Connection::open(evicted.join("evicted_context.db")).unwrap();
    evicted
        .execute_batch(
            "CREATE TABLE evicted_turns (id INTEGER PRIMARY KEY AUTOINCREMENT, source_id TEXT, timestamp TEXT NOT NULL,
                 role TEXT NOT NULL, content TEXT NOT NULL, created_at TEXT NOT NULL,
                 origin_session_id TEXT NOT NULL DEFAULT '');
             INSERT INTO evicted_turns (source_id, timestamp, role, content, created_at, origin_session_id) VALUES
                 ('turn_0:user', '2026-09-25T07:00:10+00:00', 'user', 'turn_0 说', '2026-09-25T07:00:10+00:00', 'sess_main'),
                 ('turn_0:assistant', '2026-09-25T07:00:20+00:00', 'assistant', '零答', '2026-09-25T07:00:20+00:00', 'sess_main');",
        )
        .unwrap();
    dir
}

pub fn id(old: &str) -> String {
    let created = ids::parse(AT).unwrap().as_millisecond() as u64;
    ids::session_id(created, "home/owner/conversation.db", old)
}

/// 把 `old` 迁进去，交回报告里会话那一项。
pub fn migrate(fresh: &Fresh, old: &Path, core: &mut dyn Core) -> Value {
    migrate_at(fresh, old, core, "2026-11-04T08:00:00Z")
}

/// 同 [`migrate`]，这一次在时刻 `at` 跑：同一个数据根里跑几遍，时刻要不一样。
pub fn migrate_at(fresh: &Fresh, old: &Path, core: &mut dyn Core, at: &str) -> Value {
    try_migrate_at(fresh, old, core, at).unwrap()
}

/// 同 [`migrate_at`]，迁不完的交回为什么。
pub fn try_migrate_at(
    fresh: &Fresh,
    old: &Path,
    core: &mut dyn Core,
    at: &str,
) -> Result<Value, RunError> {
    let plan = Plan {
        old: old.to_path_buf(),
        state: fresh.root.path().join("var/lib/migrate"),
        at: at.parse().unwrap(),
        root: fresh.root.clone(),
        records: miyu_migrate::records::Importer::new(|_| Err(std::io::Error::other("no im"))),
        home: None,
        space: run::free_space,
        language: miyu_migrate::words::Language::Zh,
    };
    let done = run::run(&plan, core)?;
    let agent: Value = serde_json::from_str(&std::fs::read_to_string(done.agent).unwrap()).unwrap();
    let mut items = agent["items"].as_array().unwrap().iter();
    Ok(items
        .find(|item| item["what"] == "sessions")
        .unwrap()
        .clone())
}

/// 等到 `ready` 交回东西；等太久的停下。
pub fn wait<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(got) = ready() {
            return got;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "等不到：{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 接着说一句，等这一轮说完，交回会话的日志。
pub fn say(fresh: &Fresh, core: &mut dyn Core, session: &str, text: &str) -> Vec<Value> {
    let before = logged(&fresh.root, session).len();
    core.call("session.send", json!({"session": session, "text": text}))
        .unwrap();
    wait("这一轮说完", || {
        let events = logged(&fresh.root, session);
        events[before..]
            .iter()
            .any(|event| event["kind"] == "turn.ended")
            .then_some(events)
    })
}

/// 第一次请求里示范对话后面的消息，写成短的几行：角色，每一块的字（调用写名字和参数，别的写种类和名字）。
pub fn told(script: &Script) -> Vec<String> {
    let request = &script.requests()[0].1;
    request.messages[request.stable..]
        .iter()
        .map(|message| {
            let message = serde_json::to_value(message).unwrap();
            let blocks: Vec<String> = message["blocks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|block| {
                    let cell = |key: &str| block[key].as_str().unwrap_or_default().to_string();
                    match block["type"].as_str().unwrap() {
                        "text" => cell("text"),
                        "tool_call" => format!("{}({})", cell("name"), cell("args")),
                        "reasoning" => "<reasoning>".to_string(),
                        other => format!("<{other} {}>", cell("name")),
                    }
                })
                .collect();
            format!(
                "{}: {}",
                message["role"].as_str().unwrap(),
                blocks.join(" | ")
            )
        })
        .collect()
}

/// 会话里人说过的话，照头翻到头。
pub fn shown(core: &mut dyn Core, session: &str) -> Vec<String> {
    let page = core
        .call("view.page", json!({"session": session, "turns": 50}))
        .unwrap();
    page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "message.user")
        .map(|event| {
            event["body"]["blocks"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}
