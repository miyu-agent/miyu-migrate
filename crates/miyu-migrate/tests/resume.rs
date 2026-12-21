//! 迁过来的本机会话接着聊（施工 MG-24），真核心、假模型：旧版压缩过的会话，接着说一句时发给模型的正好是「最新的摘要 + 它后面的轮 +
//! 新的一句」；被挤出的、压进摘要的轮照样翻得到；派过的子代理会话还在；附件、工具输出的全文是会话目录里的文件；没有名字的会话
//! 照新会话的规矩起标题。
//!
//! 核心把只读存档转成能接着聊的方法还没有：这里在 [`Resumable`] 里把导入的 `archive` 换成假来验日志的写法，正式的代码照旧导成存档。

#![allow(clippy::unwrap_used, reason = "测试：读坏了就该停")]

mod support;

use std::time::{Duration, Instant};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use miyu_migrate::core::{Core, Live, Said};
use miyu_migrate::run::{self, Plan};
use miyu_migrate::sessions::ids;
use miyu_session::testkit::{Play, Script};
use support::{Fresh, connect, fresh_with, logged, png};

const AT: &str = "2026-09-25T07:00:00+00:00";

/// 照常连着，只把导入的 `archive` 换成假：导进来就能接着聊。
struct Resumable(Live);

impl Core for Resumable {
    fn call(&mut self, method: &str, mut params: Value) -> Result<Value, Said> {
        if method == "session.import" {
            assert_eq!(params["archive"], true, "正式的代码照旧导成存档");
            params["archive"] = json!(false);
        }
        self.0.call(method, params)
    }
}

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
/// 轮里，一个在留着的轮里。`work` 是最后干活的目录。
fn old_root(work: &std::path::Path) -> tempfile::TempDir {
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
             data BLOB NOT NULL, created_at TEXT NOT NULL);",
    )
    .unwrap();
    for (id, kind, parent, depth) in [
        ("sess_main", "user", None, 0),
        ("sess_kid", "subagent", Some("sess_main"), 1),
        ("sess_kid2", "subagent", Some("sess_main"), 1),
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

fn id(old: &str) -> String {
    let created = ids::parse(AT).unwrap().as_millisecond() as u64;
    ids::session_id(created, "home/owner/conversation.db", old)
}

/// 把 `old` 迁进去，交回报告里会话那一项。
fn migrate(fresh: &Fresh, old: &std::path::Path, core: &mut dyn Core) -> Value {
    let plan = Plan {
        old: old.to_path_buf(),
        state: fresh.root.path().join("var/lib/migrate"),
        at: "2026-11-04T08:00:00Z".parse().unwrap(),
        root: fresh.root.clone(),
        records: miyu_migrate::records::Importer::new(|_| Err(std::io::Error::other("no im"))),
        home: None,
        space: run::free_space,
        language: miyu_migrate::words::Language::Zh,
    };
    let done = run::run(&plan, core).unwrap();
    let agent: Value = serde_json::from_str(&std::fs::read_to_string(done.agent).unwrap()).unwrap();
    agent["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["what"] == "sessions")
        .unwrap()
        .clone()
}

/// 等到 `ready` 交回东西；等太久的停下。
fn wait<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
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
fn say(fresh: &Fresh, core: &mut dyn Core, session: &str, text: &str) -> Vec<Value> {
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
fn told(script: &Script) -> Vec<String> {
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
fn shown(core: &mut dyn Core, session: &str) -> Vec<String> {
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

#[test]
fn a_compacted_session_goes_on_from_its_summary() {
    let work = tempfile::tempdir().unwrap();
    let script = Script::new([Play::Says("接上了")]).titles([Play::Says("自动起的标题")]);
    let fresh = fresh_with(&std::env::temp_dir(), script.clone());
    let old = old_root(work.path());
    let mut core = Resumable(connect(&fresh.root));
    let item = migrate(&fresh, old.path(), &mut core);
    let note = item["note"].as_str().unwrap();
    assert!(note.contains("1 个会话在旧版里压缩过"), "{note}");
    assert!(note.contains("另有 1 条摘要行没有导入"), "{note}");
    assert!(!note.contains("没有写进新版的数据根"), "{note}");

    let main = id("sess_main");
    let first = logged(&fresh.root, &main)[0].clone();
    assert_eq!(first["body"]["cwd"], work.path().to_str().unwrap());
    say(&fresh, &mut core, &main, "新的一句");
    let told = told(&script);
    let spoken: Vec<&str> = told.iter().map(String::as_str).collect();
    let [
        summary,
        third,
        read,
        silent,
        spawn,
        found,
        reported,
        answer,
        fourth,
        half,
        fifth,
        reply,
        now,
    ] = spoken[..]
    else {
        panic!("{told:#?}");
    };
    // 检查点和它后面的第一句是挨着的两条 user，核心并成一条。
    assert!(
        summary.starts_with("user: <conversation-checkpoint>")
            && summary.contains("<summary>\n前面说过的都在这里\n</summary>")
            && summary.ends_with(" | turn_3 说 | <file 清单.txt>"),
        "{summary}"
    );
    assert_eq!(
        third,
        "assistant: <reasoning> | notes_read({\"path\":\"a\"}) | shell({\"command\":\"tr)"
    );
    assert_eq!(
        read, "tool: 读到的 | <path turn_3-call_x-notes.txt>",
        "溢出的全文只带路径，出的图不带"
    );
    assert_eq!(silent, "tool: ");
    assert!(
        spawn.starts_with("assistant: 派一个 | subagent("),
        "{spawn}"
    );
    assert_eq!(found, "tool: 查到了");
    assert!(
        reported.starts_with("user: <subagent-report title=\"查第二件\" job=\"j2\""),
        "{reported}"
    );
    assert_eq!(answer, "assistant: 三答");
    assert_eq!(fourth, "user: turn_4 说");
    assert_eq!(half, "assistant: 说到一半");
    assert!(
        fifth.contains("interrupted") && fifth.ends_with(" | turn_5 说"),
        "{fifth}"
    );
    assert_eq!(reply, "assistant: 五答");
    assert!(
        now.starts_with("user: ") && now.contains(" | 新的一句"),
        "{now}"
    );
    let all = told.join("\n");
    for gone in [
        "turn_0",
        "零答",
        "turn_1",
        "一答",
        "turn_2",
        "二答",
        "作废的摘要",
    ] {
        assert!(!all.contains(gone), "{gone} 不该再发：{told:#?}");
    }

    // 压进摘要的、被挤出的照样翻得到。
    assert_eq!(
        shown(&mut core, &main),
        vec![
            "turn_0 说",
            "turn_1 说",
            "turn_2 说",
            "turn_3 说",
            "turn_4 说",
            "turn_5 说",
            "新的一句"
        ]
    );
    // 也搜得到：压进摘要的、被挤出的。
    let persona = &first["body"]["persona"];
    for words in ["一答", "零答"] {
        wait(words, || {
            let found = core
                .call("memory.turns", json!({"persona": persona, "query": words}))
                .unwrap();
            found["turns"].to_string().contains(words).then_some(())
        });
    }
    // 没有名字的会话，答完这一轮照新会话的规矩起标题。
    let title = wait("起标题", || {
        logged(&fresh.root, &main)
            .iter()
            .find(|event| event["kind"] == "session.meta_changed")
            .map(|event| event["body"]["title"].clone())
    });
    assert_eq!(title, "自动起的标题");
    assert_eq!(script.requests().len(), 1, "子代理的回报没有再叫醒它");
}

/// 父会话接着聊（载入）以后，派过的子代理会话还在：核心会在后台把它没记下 `job.started` 的子会话当成派到一半的，收进回收处。
#[test]
fn spawned_sessions_survive_going_on() {
    let work = tempfile::tempdir().unwrap();
    let fresh = fresh_with(&std::env::temp_dir(), Script::new([Play::Says("接上了")]));
    let old = old_root(work.path());
    let mut core = Resumable(connect(&fresh.root));
    migrate(&fresh, old.path(), &mut core);
    say(&fresh, &mut core, &id("sess_main"), "新的一句");
    // 收走是载入以后在后台做的，没有「做完了」的信号：等一会儿再看。
    std::thread::sleep(Duration::from_millis(500));
    for kid in ["sess_kid", "sess_kid2"] {
        assert_eq!(shown(&mut core, &id(kid)).len(), 1, "{kid}");
    }
}

/// 日志里带着路径的附件、溢出，那里真有这个文件。
#[test]
fn kept_files_are_where_the_log_says() {
    let work = tempfile::tempdir().unwrap();
    let fresh = fresh_with(&std::env::temp_dir(), Script::new([]));
    let old = old_root(work.path());
    let mut core = Resumable(connect(&fresh.root));
    migrate(&fresh, old.path(), &mut core);
    let mut kept = Vec::new();
    for event in logged(&fresh.root, &id("sess_main")) {
        for block in event["body"]["blocks"].as_array().into_iter().flatten() {
            if let Some(path) = block["path"].as_str() {
                kept.push(std::fs::read_to_string(path).unwrap());
            }
        }
    }
    assert_eq!(kept, vec!["附件的字", "很长的全文"]);
}

/// 没压缩过、最后一轮是中断的：从头带起，照样接着说；干活的目录不在了，用新会话自己的默认工作区。
#[test]
fn an_interrupted_session_without_a_summary_goes_on_from_the_start() {
    let work = tempfile::tempdir().unwrap();
    let script = Script::new([Play::Says("接上了")]);
    let fresh = fresh_with(&std::env::temp_dir(), script.clone());
    let old = old_root(work.path());
    drop(work);
    Connection::open(old.path().join("home/owner/conversation.db"))
        .unwrap()
        .execute_batch(
            "DELETE FROM turns WHERE is_summary = 1 OR turn_id IN ('turn_1', 'turn_2', 'turn_3', 'turn_5');",
        )
        .unwrap();
    let mut core = Resumable(connect(&fresh.root));
    let item = migrate(&fresh, old.path(), &mut core);
    let note = item["note"].as_str().unwrap();
    assert!(!note.contains("压缩过"), "{note}");
    let main = id("sess_main");
    let cwd = logged(&fresh.root, &main)[0]["body"]["cwd"].clone();
    assert!(
        std::path::Path::new(cwd.as_str().unwrap()).is_dir(),
        "{cwd}"
    );
    assert!(cwd.as_str().unwrap().ends_with(&main), "{cwd}");
    say(&fresh, &mut core, &main, "新的一句");
    let told = told(&script);
    assert_eq!(
        told[..4],
        [
            "user: turn_0 说",
            "assistant: 零答",
            "user: turn_4 说",
            "assistant: 说到一半"
        ]
    );
    assert_eq!(told.len(), 5, "{told:#?}");
    assert!(told[4].contains(" | 新的一句"), "{told:#?}");
}
