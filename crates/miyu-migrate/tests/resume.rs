//! 迁过来的本机会话接着聊（施工 MG-24），真核心、假模型，走正式的代码：旧版压缩过的会话，接着说一句时发给模型的正好是「最新的摘要 +
//! 它后面的轮 + 新的一句」；被挤出的、压进摘要的轮照样翻得到；派过的子代理会话还在；附件、工具输出的全文是会话目录里的文件；没有
//! 名字的会话照新会话的规矩起标题。QQ 的会话一直只能看。

#![allow(clippy::unwrap_used, reason = "测试：读坏了就该停")]

mod support;

use std::time::Duration;

use rusqlite::Connection;
use serde_json::json;

use miyu_kernel::id::SessionId;
use miyu_migrate::core::Core;
use miyu_session::testkit::{Play, Script};
use miyu_store::bundle;
use support::compacted::{id, migrate, old_root, say, shown, told, wait};
use support::{connect, fresh_with, logged};

#[test]
fn a_compacted_session_goes_on_from_its_summary() {
    let work = tempfile::tempdir().unwrap();
    let script = Script::new([Play::Says("接上了")]).titles([Play::Says("自动起的标题")]);
    let fresh = fresh_with(&std::env::temp_dir(), script.clone());
    let old = old_root(work.path());
    let mut core = connect(&fresh.root);
    let item = migrate(&fresh, old.path(), &mut core);
    let note = item["note"].as_str().unwrap();
    assert!(note.contains("1 个会话在旧版里压缩过"), "{note}");
    assert!(note.contains("另有 1 条摘要行没有导入"), "{note}");
    assert!(!note.contains("没有写进新版的数据根"), "{note}");

    assert!(note.contains("本机会话 1 个可以接着聊"), "{note}");
    assert!(note.contains("QQ 的会话 1 个是只读存档"), "{note}");

    let main = id("sess_main");
    // 先导成存档再转：核心记下了从哪一条以后才整理成记忆。直接导成普通会话的话，旧的对话会从头再整理一遍。
    let marker = |old: &str| {
        let session = SessionId::parse(&id(old)).unwrap();
        bundle::marked(&fresh.root.session_dir(&session)).unwrap()
    };
    let last = logged(&fresh.root, &main).len() as u64;
    assert!(!marker("sess_main").archive);
    assert_eq!(
        marker("sess_main").continued_after.map(|seq| seq.get()),
        Some(last)
    );
    assert!(marker("sess_qq").archive, "QQ 的仍然只能看");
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
    let mut core = connect(&fresh.root);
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
    let mut core = connect(&fresh.root);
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
    let mut core = connect(&fresh.root);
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
