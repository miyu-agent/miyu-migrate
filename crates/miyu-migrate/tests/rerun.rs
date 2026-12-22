//! 重新跑一次迁移（施工 MG-24 下），真核心、假模型：0.1.4 迁成只读存档的本机会话转成能接着聊的，日志不改、不多出一份，子代理会话还在；
//! QQ 的会话仍然只能看；再跑一遍什么都不变。日志里没有工作目录的换到旧版最后干活的目录，重跑以前就转过、说过话的（施工 MG-25）、转到
//! 一半断线的也换，你自己换过的、日志坏了的不碰；旧的对话不会再抽取成记忆。核心太旧、没转成的照旧迁完，升级以后重跑再转；你删掉的不恢复，
//! 不是迁移程序导的不碰；借快照的临时会话不留在回收处。
//!
//! `fixtures/0.1.4/` 里的两个包是发出去的 0.1.4 拿 [`old_root`] 那个旧库真打出来的：`local.miyu` 是本机会话和它的两个子代理会话，
//! `qq.miyu` 是群会话。

#![allow(clippy::unwrap_used, reason = "测试：读坏了就该停")]

mod support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use miyu_kernel::id::SessionId;
use miyu_migrate::core::{Core, Live, Said};
use miyu_session::testkit::{Play, Script};
use miyu_store::bundle;
use support::compacted::{
    id, migrate, migrate_at, old_root, say, shown, told, try_migrate_at, wait,
};
use support::{Fresh, connect, fresh, fresh_with, logged};

/// 第二遍、第三遍的时刻。
const AGAIN: &str = "2026-12-22T08:00:00Z";
const THIRD: &str = "2026-12-22T09:00:00Z";

/// 照常连着，只有方法 `.1` 照代码 `.2` 拒。
struct Refusing(Live, &'static str, &'static str);

impl Core for Refusing {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Said> {
        if method == self.1 {
            return Err(Said {
                code: self.2.to_string(),
                message: "no".to_string(),
            });
        }
        self.0.call(method, params)
    }
}

/// 照常连着，记下给哪几个会话换过工作目录（新编号）；换过 `.2` 个以后，再换就断线。
struct Moving(Live, Vec<String>, usize);

impl Moving {
    /// 不断线的。
    fn new(core: Live) -> Moving {
        Moving(core, Vec::new(), usize::MAX)
    }
}

impl Core for Moving {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Said> {
        if method == "session.set_workspace" {
            if self.1.len() == self.2 {
                return Err(Said {
                    code: "disconnected".to_string(),
                    message: "no".to_string(),
                });
            }
            self.1.push(params["session"].as_str().unwrap().to_string());
        }
        self.0.call(method, params)
    }
}

/// 照 0.1.4 那样迁过的样子：把它打的包导成只读存档。
fn migrated_by_0_1_4(core: &mut dyn Core) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/0.1.4");
    for name in ["local.miyu", "qq.miyu"] {
        let path = fixtures.join(name);
        core.call("session.import", json!({"path": path, "archive": true}))
            .unwrap();
    }
}

/// 会话 `id` 的目录。
fn dir(fresh: &Fresh, id: &str) -> PathBuf {
    fresh.root.session_dir(&SessionId::parse(id).unwrap())
}

fn archived(fresh: &Fresh, old: &str) -> bool {
    let dir = dir(fresh, &id(old));
    assert!(dir.is_dir(), "{old} 不在了");
    bundle::archived(&dir)
}

/// 数据根里每个会话的编号和日志的字节，照编号排。
fn everything(fresh: &Fresh) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = fresh
        .root
        .sessions()
        .unwrap()
        .iter()
        .map(|id| {
            let mut parts: Vec<PathBuf> = std::fs::read_dir(fresh.root.session_dir(id))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
                .collect();
            parts.sort();
            let bytes = parts.iter().flat_map(|path| std::fs::read(path).unwrap());
            (id.as_str().to_string(), bytes.collect())
        })
        .collect();
    all.sort_by(|left, right| left.0.cmp(&right.0));
    all
}

/// 会话列表里旧编号 `old` 的那一项。
fn listed(core: &mut dyn Core, old: &str) -> Value {
    let list = core.call("session.list", json!({})).unwrap();
    list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["session"] == json!(id(old)))
        .unwrap_or_else(|| panic!("列得出 {old}：{list}"))
        .clone()
}

/// 回收处里的会话。
fn trashed(core: &mut dyn Core) -> Vec<String> {
    let list = core.call("trash.list", json!({})).unwrap();
    let sessions = list["sessions"].as_array().unwrap().iter();
    sessions
        .map(|item| item["session"].as_str().unwrap().to_string())
        .collect()
}

/// 本机的三个：主会话和它的两个子代理会话。
const LOCAL: [&str; 3] = ["sess_main", "sess_kid", "sess_kid2"];

/// 会话 `old` 的日志里几条换工作目录的事件。
fn moves(fresh: &Fresh, old: &str) -> usize {
    let events = logged(&fresh.root, &id(old));
    events
        .iter()
        .filter(|event| event["kind"] == "session.workspace_changed")
        .count()
}

/// 本机的三个都能接着聊，在 `work` 里干活，日志里只换过一次目录。
fn all_moved(fresh: &Fresh, core: &mut dyn Core, work: &Path) {
    for old in LOCAL {
        assert!(!archived(fresh, old), "{old}");
        assert_eq!(moves(fresh, old), 1, "{old}");
        assert_eq!(
            listed(core, old)["cwd"],
            json!(work.to_str().unwrap()),
            "{old}"
        );
    }
}

fn note(item: &Value) -> &str {
    item["note"].as_str().unwrap()
}

#[test]
fn archives_from_0_1_4_go_on_after_a_rerun() {
    let work = tempfile::tempdir().unwrap();
    let script = Script::new([Play::Says("接上了")]);
    let fresh = fresh_with(&std::env::temp_dir(), script.clone());
    let old = old_root(work.path());
    let mut core = connect(&fresh.root);
    migrated_by_0_1_4(&mut core);
    let main = id("sess_main");
    let refused = core.call("session.send", json!({"session": main, "text": "还在吗"}));
    assert_eq!(refused.unwrap_err().code, "archived", "0.1.4 迁的只能看");
    let before = everything(&fresh);
    assert_eq!(before.len(), 4, "主会话、两个子代理、群");

    let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
    assert_eq!(item["migrated"], 2, "{item}");
    assert!(item.get("skipped").is_none(), "不再报成没迁成：{item}");
    let said = note(&item);
    assert!(said.contains("其中 2 个会话以前就迁移过"), "{said}");
    assert!(
        said.contains("有 1 个当时只能查看，这一次转换成了可以接着聊的会话"),
        "{said}"
    );
    assert!(said.contains("本机会话 1 个可以接着聊"), "{said}");
    assert!(said.contains("QQ 的会话 1 个是只读存档"), "{said}");
    assert!(!said.contains("工作目录"), "都换成了：{said}");
    assert!(
        !said.contains("压缩检查点"),
        "旧写法的日志里没有检查点：{said}"
    );
    let after = everything(&fresh);
    assert_eq!(after.len(), before.len(), "不多出一份");
    for ((id, now), (was_id, was)) in after.iter().zip(&before) {
        assert_eq!(id, was_id);
        assert!(now.starts_with(was), "{id}：原来的日志一个字节不改");
    }
    for old in LOCAL {
        assert!(!archived(&fresh, old), "{old}");
        // 0.1.4 的日志没有目录：只在末尾添一条换目录的。
        let events = logged(&fresh.root, &id(old));
        assert!(events[0]["body"].get("cwd").is_none(), "{}", events[0]);
        let moved: Vec<&Value> = events
            .iter()
            .filter(|event| event["kind"] == "session.workspace_changed")
            .collect();
        assert_eq!(moved, [events.last().unwrap()], "{old}");
        assert_eq!(
            listed(&mut core, old)["cwd"],
            json!(work.path().to_str().unwrap()),
            "{old}"
        );
    }
    let group = |all: &[(String, Vec<u8>)]| {
        let group = id("sess_qq");
        all.iter().find(|one| one.0 == group).cloned()
    };
    assert_eq!(group(&after), group(&before), "QQ 的一个字节没动");
    assert!(archived(&fresh, "sess_qq"), "QQ 的仍然只能看");

    say(&fresh, &mut core, &main, "新的一句");
    let told = told(&script);
    assert!(told[0].ends_with("turn_0 说"), "旧写法从头带起：{told:#?}");
    assert!(told.last().unwrap().contains(" | 新的一句"), "{told:#?}");
    // 收派到一半的子会话是载入以后在后台做的，没有「做完了」的信号：等一会儿再看。
    std::thread::sleep(Duration::from_millis(500));
    for kid in ["sess_kid", "sess_kid2"] {
        assert_eq!(shown(&mut core, &id(kid)).len(), 1, "{kid}");
    }

    let before = everything(&fresh);
    let item = migrate_at(&fresh, old.path(), &mut core, THIRD);
    assert_eq!(item["migrated"], 2, "{item}");
    assert!(item.get("skipped").is_none(), "{item}");
    let said = note(&item);
    assert!(said.contains("其中 2 个会话以前就迁移过"), "{said}");
    assert!(said.contains("本机会话 1 个可以接着聊"), "{said}");
    assert!(!said.contains("这一次转换成了"), "{said}");
    assert_eq!(everything(&fresh), before, "第三遍什么都不变");
    assert!(!archived(&fresh, "sess_main"), "没有变回存档");
    assert!(archived(&fresh, "sess_qq"));
}

/// 用 0.1.5 迁过、接着聊了一句的，再跑也是什么都不变。
#[test]
fn a_continued_session_is_left_alone_by_a_rerun() {
    let work = tempfile::tempdir().unwrap();
    let fresh = fresh_with(
        &std::env::temp_dir(),
        Script::new([Play::Says("接上了")]).titles([Play::Says("标题")]),
    );
    let old = old_root(work.path());
    let mut core = connect(&fresh.root);
    migrate(&fresh, old.path(), &mut core);
    say(&fresh, &mut core, &id("sess_main"), "新的一句");
    let before = everything(&fresh);
    let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
    assert!(item.get("skipped").is_none(), "{item}");
    assert!(!note(&item).contains("这一次转换成了"), "{item}");
    assert_eq!(everything(&fresh).len(), before.len());
    let main = logged(&fresh.root, &id("sess_main"));
    assert!(main.iter().any(|event| event["kind"] == "message.user"
        && event["body"]["blocks"].to_string().contains("新的一句")));
    assert!(!archived(&fresh, "sess_main"));
}

/// 核心没有 `session.unarchive`：照旧迁完，报告叫你升级以后重跑；升级以后重跑就转了。
#[test]
fn a_core_without_the_method_still_takes_everything() {
    let work = tempfile::tempdir().unwrap();
    let fresh = fresh();
    let old = old_root(work.path());
    let mut core = connect(&fresh.root);
    // 真核心对没有的方法就是这么拒的。
    let unknown = core.call("session.no_such_method", json!({})).unwrap_err();
    assert_eq!(unknown.code, "unknown_method");
    let mut core = Refusing(core, "session.unarchive", "unknown_method");
    let item = migrate(&fresh, old.path(), &mut core);
    assert_eq!(item["migrated"], 2, "{item}");
    assert_eq!(item["status"], "migrated", "{item}");
    let said = note(&item);
    assert!(
        said.contains("本机会话 1 个目前只能查看和搜索") && said.contains("请升级 Miyu"),
        "{said}"
    );
    assert!(!said.contains("可以接着聊：打开会话"), "{said}");
    assert!(archived(&fresh, "sess_main"));

    let mut core = Moving::new(core.0);
    let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
    let said = note(&item);
    assert!(said.contains("有 1 个当时只能查看"), "{said}");
    assert_eq!(core.1, [""; 0], "0.1.5 起日志第一条就写着目录：不用换");
    for old in LOCAL {
        assert!(!archived(&fresh, old), "{old}");
        let events = logged(&fresh.root, &id(old));
        assert_eq!(
            events[0]["body"]["cwd"],
            json!(work.path().to_str().unwrap())
        );
        assert_eq!(moves(&fresh, old), 0, "{old}");
    }
}

/// 核心没转成：不算没迁成，数出来，说重跑会再转。以前迁的也一样；还是存档的不去换目录（核心不收）。
#[test]
fn a_refused_conversion_is_reported_not_fatal() {
    for earlier in [false, true] {
        let work = tempfile::tempdir().unwrap();
        let fresh = fresh();
        let old = old_root(work.path());
        let mut core = Refusing(connect(&fresh.root), "session.unarchive", "internal_error");
        if earlier {
            migrated_by_0_1_4(&mut core);
        }
        let item = migrate(&fresh, old.path(), &mut core);
        assert_eq!(item["migrated"], 2, "{item}");
        assert!(item.get("skipped").is_none(), "{item}");
        let said = note(&item);
        assert!(
            said.contains("本机会话 1 个没有转换成功（internal_error）")
                && said.contains("重新运行一次迁移"),
            "{said}"
        );
        assert!(!said.contains("工作目录"), "{earlier}：{said}");
        assert!(archived(&fresh, "sess_main"));
    }
}

/// 迁过来以后你在新版里删掉的：回收处里那一份和这一次拼的对不上，不恢复，报告里说清楚。
#[test]
fn a_session_you_deleted_stays_deleted() {
    let work = tempfile::tempdir().unwrap();
    let fresh = fresh();
    let old = old_root(work.path());
    let mut core = connect(&fresh.root);
    migrated_by_0_1_4(&mut core);
    let main = id("sess_main");
    core.call("session.delete", json!({"session": main}))
        .unwrap();
    let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
    assert_eq!(
        item["skipped"],
        json!([{"key": "sess_main", "why": "deleted"}]),
        "{item}"
    );
    assert!(
        note(&item).contains("有 1 个会话以前迁移过，后来你在新版里删除了"),
        "{item}"
    );
    assert!(!dir(&fresh, &main).exists(), "没有恢复");
    assert_eq!(trashed(&mut core), [main], "你删的还在回收处里");
}

/// 同编号的存档不是迁移程序导进去的（核心记的来处不是它）：内容一样的、不一样的都不碰。
#[test]
fn archives_that_are_not_ours_are_never_converted() {
    let work = tempfile::tempdir().unwrap();
    let old = old_root(work.path());
    for earlier in ["same", "other"] {
        let fresh = fresh();
        let mut core = connect(&fresh.root);
        match earlier {
            "same" => {
                let mut core =
                    Refusing(connect(&fresh.root), "session.unarchive", "unknown_method");
                migrate(&fresh, old.path(), &mut core);
            }
            _ => migrated_by_0_1_4(&mut core),
        }
        // 当成你从别处导出、再导进来的：来处是一个核心的版本。
        let marker = dir(&fresh, &id("sess_main")).join(bundle::MARKER);
        let mut told: Value = serde_json::from_slice(&std::fs::read(&marker).unwrap()).unwrap();
        assert!(told["miyu"].as_str().unwrap().starts_with("miyu-migrate "));
        told["miyu"] = json!("2026.12.4");
        std::fs::write(&marker, told.to_string()).unwrap();

        let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
        assert!(archived(&fresh, "sess_main"), "{earlier}");
        let said = note(&item);
        assert!(!said.contains("可以接着聊"), "{earlier}：{said}");
        match earlier {
            "same" => assert!(item.get("skipped").is_none(), "{item}"),
            _ => assert_eq!(
                item["skipped"],
                json!([{"key": "sess_main", "why": "import-session_exists"}])
            ),
        }
    }
}

/// 旧版最后干活的目录不在了的、核心不收的（经链接落在新版的数据根里）：换成会话自己的默认工作区，目录建好。子会话用主会话的那一个。
#[test]
fn an_unusable_directory_becomes_the_default_workspace() {
    let cases: &[&str] = if cfg!(unix) {
        &["gone", "linked"]
    } else {
        &["gone"]
    };
    for case in cases {
        let work = tempfile::tempdir().unwrap();
        let place = work.path().join("project");
        let fresh = fresh();
        let old = old_root(&place);
        let mut core = connect(&fresh.root);
        migrated_by_0_1_4(&mut core);
        #[cfg(unix)]
        if *case == "linked" {
            std::os::unix::fs::symlink(fresh.root.path(), &place).unwrap();
        }
        let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
        assert!(!note(&item).contains("工作目录"), "{case}：{item}");
        let main = SessionId::parse(&id("sess_main")).unwrap();
        let own = fresh.root.session_workspace(&main);
        assert!(own.is_dir(), "{case}：建好了");
        for old in LOCAL {
            let entry = listed(&mut core, old);
            assert_eq!(entry["cwd"], json!(own.to_str().unwrap()), "{case} {old}");
            assert_eq!(entry["cwd"], entry["default_workspace"], "{case} {old}");
        }
    }
}

/// 重跑以前就转过来、说过话的（对存档说话，新的核心自动转；钉住的这一版还没有，先转再说，日志一样）：重跑换到旧版最后干活的目录，子代理
/// 会话也换，说过的话都在；第三遍什么都不变。
#[test]
fn a_session_you_went_on_with_before_the_rerun_moves_too() {
    let work = tempfile::tempdir().unwrap();
    let script = Script::new([Play::Says("在家"), Play::Says("到了")]);
    let fresh = fresh_with(&std::env::temp_dir(), script);
    let old = old_root(work.path());
    let mut core = Moving::new(connect(&fresh.root));
    migrated_by_0_1_4(&mut core);
    let main = id("sess_main");
    core.call("session.unarchive", json!({"session": main}))
        .unwrap();
    // 每一轮的开头都记着那时的目录：是核心退到的家目录，不是你挑的。
    let started = |events: &[Value]| {
        let mut events = events.iter().rev();
        let event = events.find(|event| event["kind"] == "turn.started");
        event.unwrap()["body"]["cwd"].clone()
    };
    let events = say(&fresh, &mut core, &main, "重跑以前说的");
    assert_eq!(started(&events), "~");
    for old in LOCAL {
        assert!(!archived(&fresh, old), "{old}");
        assert_eq!(listed(&mut core, old)["cwd"], "~", "{old}");
    }

    let before = everything(&fresh);
    let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
    assert_eq!(item["migrated"], 2, "{item}");
    assert!(item.get("skipped").is_none(), "{item}");
    let said = note(&item);
    assert!(said.contains("本机会话 1 个可以接着聊"), "{said}");
    assert!(!said.contains("这一次转换成了"), "早就转了：{said}");
    assert!(!said.contains("工作目录"), "都换成了：{said}");
    all_moved(&fresh, &mut core, work.path());
    assert_eq!(core.1, LOCAL.map(id));
    let after = everything(&fresh);
    assert_eq!(after.len(), before.len(), "不多出一份");
    for ((id, now), (was_id, was)) in after.iter().zip(&before) {
        assert_eq!(id, was_id);
        assert!(now.starts_with(was), "{id}：原来的日志、说过的话都在");
    }
    let events = say(&fresh, &mut core, &main, "重跑以后说的");
    assert_eq!(started(&events), json!(work.path().to_str().unwrap()));

    let before = everything(&fresh);
    migrate_at(&fresh, old.path(), &mut core, THIRD);
    assert_eq!(everything(&fresh), before, "第三遍一个字节不变");
    assert_eq!(core.1.len(), LOCAL.len(), "第三遍不再换");
}

/// 转了、还没换目录（一个都没换、换到一半）就断线的：再跑一次补上，换过的不重复换。
#[test]
fn a_rerun_finishes_what_a_lost_connection_left() {
    for moved in [0, 1] {
        let work = tempfile::tempdir().unwrap();
        let fresh = fresh();
        let old = old_root(work.path());
        let mut core = Moving(connect(&fresh.root), Vec::new(), moved);
        migrated_by_0_1_4(&mut core);
        let lost = try_migrate_at(&fresh, old.path(), &mut core, AGAIN).unwrap_err();
        assert!(lost.to_string().contains("disconnected"), "{lost}");
        let left = LOCAL.map(|old| (archived(&fresh, old), moves(&fresh, old)));
        assert_eq!(
            left,
            [(false, moved), (false, 0), (false, 0)],
            "都转了，换了 {moved} 个"
        );

        let mut core = Moving::new(core.0);
        let item = migrate_at(&fresh, old.path(), &mut core, THIRD);
        assert!(!note(&item).contains("工作目录"), "{moved}：{item}");
        all_moved(&fresh, &mut core, work.path());
        assert_eq!(core.1, LOCAL.map(id)[moved..], "{moved}：只换剩下的");

        let before = everything(&fresh);
        migrate_at(&fresh, old.path(), &mut core, "2026-12-22T10:00:00Z");
        assert_eq!(everything(&fresh), before, "{moved}");
        assert_eq!(core.1.len(), LOCAL.len() - moved, "{moved}：不再换");
    }
}

/// 转过来以后你自己换过目录的（迁移程序换过以后再换的、它没换过你先换的、换出去又换回家目录的），再跑一次不碰。
#[test]
fn a_directory_you_chose_stays() {
    for moved_first in [true, false] {
        let (work, mine) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let fresh = fresh();
        let old = old_root(work.path());
        let mut core = connect(&fresh.root);
        migrated_by_0_1_4(&mut core);
        match moved_first {
            true => drop(migrate_at(&fresh, old.path(), &mut core, AGAIN)),
            false => {
                let main = json!({"session": id("sess_main")});
                core.call("session.unarchive", main).unwrap();
            }
        }
        let mine = mine.path().to_str().unwrap();
        for (old, cwd) in [("sess_main", mine), ("sess_kid", mine), ("sess_kid", "~")] {
            core.call(
                "session.set_workspace",
                json!({"session": id(old), "cwd": cwd}),
            )
            .unwrap();
        }
        let before = everything(&fresh);
        let mut core = Moving::new(core);
        migrate_at(&fresh, old.path(), &mut core, THIRD);
        let kid2 = id("sess_kid2");
        for (now, was) in everything(&fresh).iter().zip(&before) {
            assert_eq!(now.0, was.0);
            // 你没换过的那一个，它没换过的这一次换。
            assert_eq!(now.1 == was.1, moved_first || now.0 != kid2, "{}", now.0);
        }
        for (old, cwd) in [
            ("sess_main", mine),
            ("sess_kid", "~"),
            ("sess_kid2", work.path().to_str().unwrap()),
        ] {
            assert_eq!(listed(&mut core, old)["cwd"], json!(cwd), "{old}");
        }
        let moved: &[String] = if moved_first { &[] } else { &[kid2] };
        assert_eq!(core.1, moved, "{moved_first}");
    }
}

/// 这一版新迁的，日志第一条就写着目录：头一遍、接着说过以后再跑，都不调 `session.set_workspace`。
#[test]
fn a_newly_migrated_session_is_never_moved() {
    let work = tempfile::tempdir().unwrap();
    let script = Script::new([Play::Says("接上了")]).titles([Play::Says("标题")]);
    let fresh = fresh_with(&std::env::temp_dir(), script);
    let old = old_root(work.path());
    let mut core = Moving::new(connect(&fresh.root));
    migrate(&fresh, old.path(), &mut core);
    say(&fresh, &mut core, &id("sess_main"), "新的一句");
    migrate_at(&fresh, old.path(), &mut core, AGAIN);
    assert_eq!(core.1, [""; 0]);
    for old in LOCAL {
        assert_eq!(moves(&fresh, old), 0, "{old}");
        assert_eq!(
            listed(&mut core, old)["cwd"],
            json!(work.path().to_str().unwrap()),
            "{old}"
        );
    }
}

/// 日志有一行坏了的（头一行、中间、最后）：认不出换没换过，当有目录，不碰；别的会话照换，照旧迁完。
#[test]
fn a_broken_log_is_left_alone() {
    for broken in ["first", "middle", "last"] {
        let work = tempfile::tempdir().unwrap();
        let fresh = fresh();
        let old = old_root(work.path());
        let mut core = Moving::new(connect(&fresh.root));
        migrated_by_0_1_4(&mut core);
        let main = id("sess_main");
        core.call("session.unarchive", json!({"session": main}))
            .unwrap();
        let log = dir(&fresh, &main).join("000000000001.jsonl");
        let text = std::fs::read_to_string(&log).unwrap();
        let mut lines: Vec<&str> = text.lines().collect();
        let at = match broken {
            "first" => 0,
            "middle" => lines.len() / 2,
            _ => lines.len() - 1,
        };
        lines[at] = "{坏了";
        std::fs::write(&log, lines.join("\n") + "\n").unwrap();

        let before = std::fs::read(&log).unwrap();
        let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
        assert_eq!(item["migrated"], 2, "{broken}：{item}");
        assert!(!note(&item).contains("工作目录"), "{broken}：{item}");
        assert_eq!(core.1, [id("sess_kid"), id("sess_kid2")], "{broken}");
        assert_eq!(std::fs::read(&log).unwrap(), before, "{broken}");
    }
}

/// 换不成目录的不算没迁成，会话照样能接着聊，数出来。
#[test]
fn a_refused_directory_is_reported_not_fatal() {
    let work = tempfile::tempdir().unwrap();
    let script = Script::new([Play::Says("接上了")]);
    let fresh = fresh_with(&std::env::temp_dir(), script);
    let old = old_root(work.path());
    let mut core = connect(&fresh.root);
    migrated_by_0_1_4(&mut core);
    let mut core = Refusing(core, "session.set_workspace", "internal_error");
    let item = migrate_at(&fresh, old.path(), &mut core, AGAIN);
    assert_eq!(item["migrated"], 2, "{item}");
    assert!(item.get("skipped").is_none(), "{item}");
    let said = note(&item);
    assert!(
        said.contains("有 3 个会话（包括子代理会话）没有换到以前使用的工作目录（internal_error）")
            && said.contains("你的家目录"),
        "{said}"
    );
    assert!(said.contains("本机会话 1 个可以接着聊"), "{said}");
    say(&fresh, &mut core.0, &id("sess_main"), "新的一句");
}

/// 借快照的临时会话不留在回收处；你自己删过的还在。核心没有 `trash.purge` 的留着，照旧迁完。
#[test]
fn the_borrowed_session_does_not_stay_in_the_trash() {
    let work = tempfile::tempdir().unwrap();
    let old = old_root(work.path());
    let fresh = fresh();
    let mut core = connect(&fresh.root);
    assert_eq!(migrate(&fresh, old.path(), &mut core)["migrated"], 2);
    assert_eq!(trashed(&mut core), [""; 0]);

    let mine = core.call("session.create", json!({})).unwrap()["session"].clone();
    core.call("session.delete", json!({"session": mine}))
        .unwrap();
    assert_eq!(trashed(&mut core), [mine.as_str().unwrap()]);
    migrate_at(&fresh, old.path(), &mut core, AGAIN);
    assert_eq!(trashed(&mut core), [mine.as_str().unwrap()], "你删的还在");

    let mut core = Refusing(core, "trash.purge", "unknown_method");
    let item = migrate_at(&fresh, old.path(), &mut core, THIRD);
    assert_eq!(item["status"], "migrated", "{item}");
    assert_eq!(trashed(&mut core.0).len(), 2, "临时会话留在回收处");
}

/// 转过来以后只有新说的话会抽取成记忆。对照：同一个包直接导成普通会话的，旧的对话跟着一起送去抽取。
#[test]
fn only_what_you_say_after_the_conversion_becomes_memories() {
    for converted in [true, false] {
        let work = tempfile::tempdir().unwrap();
        let script = Script::new([Play::Says("新答一"), Play::Says("新答二")]).once(["{}"]);
        let fresh = fresh_with(&std::env::temp_dir(), script.clone());
        let old = old_root(work.path());
        let mut core = connect(&fresh.root);
        // 不等闲着：说满两轮就抽。
        core.call(
            "config.set",
            json!({"changes": [{"key": "memory.extract_max_turns", "value": 2}]}),
        )
        .unwrap();
        if converted {
            migrated_by_0_1_4(&mut core);
            migrate_at(&fresh, old.path(), &mut core, AGAIN);
        } else {
            let path =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/0.1.4/local.miyu");
            core.call("session.import", json!({"path": path, "archive": false}))
                .unwrap();
        }
        let main = id("sess_main");
        say(&fresh, &mut core, &main, "新的第一句");
        say(&fresh, &mut core, &main, "新的第二句");
        let asked = wait("送去抽取", || script.asked().first().cloned());
        let sent = serde_json::to_string(&asked.messages).unwrap();
        assert!(sent.contains("新的第二句"), "{sent}");
        for old in ["turn_0 说", "turn_3 说", "五答"] {
            assert_eq!(sent.contains(old), !converted, "{converted} {old}：{sent}");
        }
    }
}
