//! 本机会话的日志写成接得下去的样子（施工 MG-24）：开头照借来的抄、摘要写成检查点、供应商不收的名字和空白换掉、派出去的子代理
//! 写成任务；场所会话的照旧写。

use serde_json::{Value, json};

use super::super::*;
use super::{HEAD, kinds, ledger_ok, session, turn};

/// 借来的那一份：核心造会话时写的几格，连同只属于那个临时会话的。
fn local() -> Local {
    Local {
        opened: json!({
            "venue": "local",
            "policy": "sha256:1111111111111111111111111111111111111111111111111111111111111111",
            "persona": "persona-borrowed",
            "permission": {"level": "read_only", "read_only": true},
            "preset": "careful",
            "cwd": "/tmp/borrowed",
            "model": "deepseek/before",
            "origin": "migrate",
            "oneshot": true,
        }),
        cwd: "/home/me/work".to_string(),
        ..Local::default()
    }
}

fn head(local: &Local) -> Head<'_> {
    Head {
        local: Some(local),
        ..HEAD
    }
}

/// 压进摘要的一轮、被挤出的一轮、摘要行。
fn hidden(id: &str, seq: i64) -> Turn {
    Turn {
        hidden: true,
        ..turn(id, seq)
    }
}

fn evicted(id: &str, seq: i64) -> Turn {
    Turn {
        evicted: true,
        ..turn(id, seq)
    }
}

fn summary(id: &str, seq: i64, hidden: bool) -> Turn {
    Turn {
        summary: true,
        hidden,
        ..turn(id, seq)
    }
}

fn of<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|event| event["kind"] == kind)
        .collect()
}

#[test]
fn the_opening_copies_what_a_new_session_gets() {
    let mut local = local();
    let built = build(
        &head(&local),
        &session(""),
        &[turn("turn_a", 1)],
        &Attached::default(),
    );
    ledger_ok(&built.events);
    assert_eq!(
        built.events[0]["body"],
        json!({
            "venue": "local",
            "policy": HEAD.policy,
            "persona": "persona-1",
            "permission": {"level": "read_only", "read_only": true},
            "preset": "careful",
            "cwd": "/home/me/work",
        }),
        "权限、预设照抄；起标题没写不起，就照新会话的规矩起；临时会话自己的几格不抄"
    );
    assert!(built.events[0].get("cause").is_none());

    local.workspace_from = Some("main".to_string());
    local.job = Some("j2".to_string());
    let child = Head {
        parent: Some(("0192b1a0-0000-7000-8000-000000000001", 1)),
        ..head(&local)
    };
    let built = build(&child, &session(""), &[], &Attached::default());
    let opened = &built.events[0];
    assert_eq!(opened["cause"], "0192b1a0-0000-7000-8000-000000000001/j2");
    assert_eq!(opened["body"]["workspace_from"], "main");
    assert_eq!(opened["body"]["depth"], 1);
}

#[test]
fn the_latest_summary_becomes_a_checkpoint_after_the_kept_turns() {
    let local = local();
    let turns = [
        evicted("turn_0", 0),
        hidden("turn_a", 1),
        summary("summary_1", 2, true),
        hidden("turn_b", 3),
        turn("turn_c", 4),
        summary("summary_2", 5, false),
        turn("turn_d", 6),
    ];
    let built = build(&head(&local), &session(""), &turns, &Attached::default());
    let one = [
        "message.user",
        "turn.started",
        "message.assistant",
        "turn.ended",
    ];
    let mut expected = vec!["session.created"];
    for _ in 0..4 {
        expected.extend(one);
    }
    expected.extend(["turn.started", "context.compacted", "turn.ended"]);
    expected.extend(one);
    assert_eq!(kinds(&built.events), expected);
    let compacted = of(&built.events, "context.compacted")[0];
    // 第 1 条开头，被挤出的、压进摘要的三轮是第 2～13 条，留下来的 turn_c 从第 14 条起。
    assert_eq!(
        compacted["body"],
        json!({"upto": 13, "summary": "summary_2 回复"})
    );
    assert_eq!(compacted["seq"], 19);
    assert_eq!(compacted["turn"], 18);
    assert_eq!(built.events[17]["body"], json!({}), "不是哪句话引起的");
    assert_eq!(
        (built.turns, built.checkpoints, built.summaries),
        (5, 1, 1),
        "作废的摘要行跳过"
    );
}

#[test]
fn a_checkpoint_waits_for_the_last_turn_it_replaces() {
    let local = local();
    let turns = [
        hidden("turn_a", 1),
        summary("summary_1", 2, false),
        hidden("turn_b", 3),
        turn("turn_c", 4),
    ];
    let built = build(&head(&local), &session(""), &turns, &Attached::default());
    ledger_ok(&built.events);
    let compacted = of(&built.events, "context.compacted")[0];
    assert_eq!(
        (compacted["seq"].clone(), compacted["body"]["upto"].clone()),
        (json!(11), json!(9))
    );

    // 压缩以后没再说过：替代到检查点前面的最后一条。
    let built = build(
        &head(&local),
        &session(""),
        &turns[..2],
        &Attached::default(),
    );
    ledger_ok(&built.events);
    let compacted = of(&built.events, "context.compacted")[0];
    assert_eq!(compacted["body"]["upto"], 5);
}

#[test]
fn sessions_without_a_live_summary_and_venue_sessions_get_no_checkpoint() {
    let local = local();
    let turns = [
        hidden("turn_a", 1),
        summary("summary_1", 2, true),
        turn("turn_b", 3),
    ];
    let built = build(&head(&local), &session(""), &turns, &Attached::default());
    assert!(of(&built.events, "context.compacted").is_empty());
    assert_eq!((built.checkpoints, built.summaries), (0, 1));

    let turns = [hidden("turn_a", 1), summary("summary_1", 2, false)];
    let built = build(&HEAD, &session(""), &turns, &Attached::default());
    assert!(of(&built.events, "context.compacted").is_empty());
    assert_eq!((built.checkpoints, built.summaries), (0, 1));
}

/// 名字、参数、空白都换成供应商收的；同一轮在场所会话里照旧一字不差。
#[test]
fn what_providers_refuse_is_cleaned_only_where_the_session_goes_on() {
    let mut one = turn("turn_a", 1);
    one.user_content = " ".to_string();
    one.assistant_content = "\n\n".to_string();
    one.tool_flow = Some(
        json!([{"assistant_content": "\n", "calls": [
            {"id": "x", "name": "notes.read", "arguments": "\"{\\\"a\\\":1}\"", "output": " \n"}
        ]}])
        .to_string(),
    );
    let shape = |head: &Head<'_>| {
        let built = build(
            head,
            &session(""),
            std::slice::from_ref(&one),
            &Attached::default(),
        );
        ledger_ok(&built.events);
        built
            .events
            .iter()
            .filter(|event| event["body"].get("blocks").is_some())
            .map(|event| event["body"]["blocks"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shape(&head(&local())),
        vec![
            json!([{"type": "text", "text": "[旧版没有留下这句话]"}]),
            json!([{"type": "tool_call", "call_id": "call_4_1", "name": "notes_read", "args": "{\"a\":1}"}]),
            json!([{"type": "text", "text": ""}]),
        ]
    );
    assert_eq!(
        shape(&HEAD),
        vec![
            json!([{"type": "text", "text": " "}]),
            json!([
                {"type": "text", "text": "\n"},
                {"type": "tool_call", "call_id": "call_4_1", "name": "notes.read", "args": "\"{\\\"a\\\":1}\""}
            ]),
            json!([{"type": "text", "text": " \n"}]),
            json!([{"type": "text", "text": "\n\n"}]),
        ]
    );
}

/// 只传了附件、没写字的一轮：交给模型的原文里抄着附件的内容，只留附件那一块。
#[test]
fn a_turn_with_only_attachments_does_not_carry_them_twice() {
    let mut one = turn("turn_a", 1);
    one.user_content =
        "\n\n<user-attachment name=\"a.txt\" path=\"/x\">\n附件的字\n</user-attachment>"
            .to_string();
    let media = Media {
        blob: format!("sha256:{}", "b".repeat(64)),
        name: "a.txt".to_string(),
        media_type: "text/plain".to_string(),
        size: None,
        path: Some("/root/sessions/x/attachments/a.txt".to_string()),
    };
    let built = build(
        &head(&local()),
        &session(""),
        &[one],
        &Attached {
            user: [("turn_a".to_string(), vec![media.clone()])].into(),
            ..Attached::default()
        },
    );
    ledger_ok(&built.events);
    assert_eq!(
        built.events[1]["body"]["blocks"],
        json!([{"type": "file", "blob": media.blob, "name": "a.txt", "media_type": "text/plain",
                "path": "/root/sessions/x/attachments/a.txt"}])
    );
}

/// 派子代理的那次调用记下任务，回报接在这一次来回的结果都齐了以后；哪一次派的不知道了的记在头一次调用上。
#[test]
fn spawned_sessions_become_finished_jobs() {
    let child = |old: &str, n: u64| Child {
        old: old.to_string(),
        id: format!("0192b1a0-0000-7000-8000-00000000000{n}"),
        job: format!("j{n}"),
        title: "子代理".to_string(),
    };
    let local = Local {
        children: vec![child("sess_lost", 1), child("sess_kid", 2)],
        ..local()
    };
    let mut one = turn("turn_a", 1);
    one.tool_flow = Some(
        json!([{"calls": [
            {"id": "x", "name": "read", "arguments": "{}", "output": "o"},
            {"id": "y", "name": "subagent", "arguments": "{\"description\":\"查 CI\"}", "output": "查了", "child_session_id": "sess_kid"},
            {"id": "z", "name": "read", "arguments": "{}", "output": "o"}
        ]}])
        .to_string(),
    );
    let built = build(&head(&local), &session(""), &[one], &Attached::default());
    assert_eq!(
        kinds(&built.events),
        vec![
            "session.created",
            "message.user",
            "turn.started",
            "message.assistant",
            "tool.result",
            "tool.result",
            "tool.result",
            "child.reported",
            "child.reported",
            "message.assistant",
            "turn.ended"
        ]
    );
    let started = |job: &str, title: &str, n: u64| {
        json!([{"kind": "job.started", "job": job, "what": "agent", "title": title,
                "session": format!("0192b1a0-0000-7000-8000-00000000000{n}")}])
    };
    assert_eq!(
        built.events[4]["body"]["effects"],
        started("j1", "子代理", 1)
    );
    assert_eq!(
        built.events[5]["body"]["effects"],
        started("j2", "查 CI", 2)
    );
    assert!(built.events[6]["body"].get("effects").is_none());
    let reported = of(&built.events, "child.reported");
    assert_eq!(reported[1]["body"]["job"], "j2");
    assert_eq!(reported[1]["body"]["reason"], "done");
    assert_eq!(reported[1]["by"]["kind"], "session");
}

/// 给人看的图不进模型看得到的块；别的照先后接在字后面。
#[test]
fn pictures_shown_to_people_are_sent_not_put_in_blocks() {
    let mut one = turn("turn_a", 1);
    one.tool_flow = Some(
        json!([{"calls": [{"id": "x", "name": "shot", "arguments": "{}", "output": "截好了"}]}])
            .to_string(),
    );
    let image = json!({"blob": format!("sha256:{}", "a".repeat(64)), "name": "a.png",
        "media_type": "image/png", "width": 2, "height": 3});
    let path = json!({"type": "path", "name": "a.txt", "path": "/x/a.txt", "size": 3});
    let built = build(
        &head(&local()),
        &session(""),
        &[one],
        &Attached {
            tools: [(
                ("turn_a".to_string(), "x".to_string()),
                vec![Piece::Sent(image.clone()), Piece::Block(path.clone())],
            )]
            .into(),
            ..Attached::default()
        },
    );
    ledger_ok(&built.events);
    let result = of(&built.events, "tool.result")[0];
    assert_eq!(
        result["body"]["blocks"],
        json!([{"type": "text", "text": "截好了"}, path])
    );
    assert_eq!(result["body"]["sent"], json!([image]));
    assert_eq!(built.tool_blocks, 2);
}

/// 干活的目录：最后一轮的，还在、不在旧根新根里的才算。
#[test]
fn the_workplace_is_the_last_folder_that_still_exists() {
    let dir = tempfile::tempdir().unwrap();
    let (work, old, new) = (
        dir.path().join("work"),
        dir.path().join("old"),
        dir.path().join("new"),
    );
    for one in [&work, &old, &new] {
        std::fs::create_dir_all(one.join("in")).unwrap();
    }
    let at = |dirs: &[&std::path::Path]| {
        let turns: Vec<Turn> = dirs
            .iter()
            .enumerate()
            .map(|(n, dir)| Turn {
                workspace: Some(dir.to_string_lossy().into_owned()),
                ..turn("turn", n as i64)
            })
            .collect();
        import::workplace(&turns, &old, &new)
    };
    assert_eq!(at(&[&old.join("in"), &work]).as_deref(), work.to_str());
    assert_eq!(
        at(&[&work, std::path::Path::new("")]).as_deref(),
        work.to_str(),
        "没写的不算"
    );
    assert_eq!(at(&[&work, &old.join("in")]), None);
    assert_eq!(at(&[&work, &new.join("in")]), None);
    assert_eq!(at(&[&work.join("gone")]), None);
    assert_eq!(at(&[std::path::Path::new("in")]), None);
    assert_eq!(at(&[]), None);
}
