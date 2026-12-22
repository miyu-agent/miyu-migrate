//! 主会话名下的子代理会话，这一次各是怎么样的；父会话还在、自己却不在了的补回来（施工 MG-26）。
//!
//! 0.1.4 和更早的版本没有在父会话的日志里记下派过谁（`job.started`）。2026.12.4 和更早的核心载入这样的父会话时，把它的子代理会话当成派到
//! 一半的，挪进回收处，满 7 天删掉。主会话自己没事，所以重跑时核心回 `session_exists`，整个包不导，收走的不会自己回来。
//!
//! - 只补父会话还在、是迁移程序导进去的（[`Owner::Ours`]），先父后子：父会话没有补回来的，它派的也不补。主会话不在了的是你删掉的，走不到
//!   这里（[`super::import::one`]）。
//! - 还在回收处里的经 `trash.restore` 恢复。每次只说一个编号，是照旧编号算出来的；它派的也在回收处里的，核心跟着一起恢复。
//! - 回收处里也没有了的，拿它一个打成包重新导入。核心收只有子会话的包：父会话在不在包里它不查，照日志第一条的 `parent` 认。
//! - 你单独删掉一个子代理会话，留下的样子和误收的一样，分不出来，也会恢复；报告里写明。

use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

use miyu_client::places::DataRoot;
use miyu_kernel::event::{Body, Effect};
use miyu_kernel::id::{Seq, SessionId};
use miyu_store::log::{Flow, read_range_only};

use crate::core::{Core, Said};

use super::going_on::{Owner, fatal, owner, trashed};
use super::kept::Kept;
use super::stage::Stage;

/// 一个子代理会话，照这一次拼的。
pub struct Child {
    /// 新编号。
    pub id: String,
    /// 直接派它的那个会话（新编号）。
    pub parent: String,
    /// 第几层：主会话派的是 1。
    pub depth: u64,
    /// 事件。
    pub events: Vec<Value>,
    /// 要落成文件的附件；QQ 会话派的没有。
    pub kept: Option<Kept>,
}

/// 一个主会话名下的子代理会话，这一次各是怎么样的。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Children {
    /// 和主会话一起，头一次导进去的。
    pub together: u64,
    /// 以前就迁移过、还在的。
    pub before: u64,
    /// 从回收处恢复的。
    pub restored: u64,
    /// 主会话还在、它不在了，重新导入的。
    pub reimported: u64,
    /// 不在了、这一次没有补回来的：一个会话一条核心的代码，父会话也没有补回来的写父会话的那一条。
    pub lost: Vec<String>,
    /// 重新导入的里面没写成的文件。
    pub unwritten: u64,
}

/// 补回来的一次。
enum Back {
    /// 恢复了哪几个：它自己和跟着它回来的。
    Restored(Vec<String>),
    /// 重新导入了，有几个文件没写成。
    Imported(u64),
}

/// 看一遍主会话名下的子代理会话 `children`，不在了的补回来。`before` 是主会话以前就导过，`added` 是这一次随包导进去的。都在的不问
/// 核心一句。
///
/// # Errors
///
/// 连接断了。核心没有 `trash.restore`、恢复不了的不算，记进 [`Children::lost`]。
pub fn settle(
    core: &mut dyn Core,
    root: &DataRoot,
    (stage, exported): (&Stage, &str),
    (before, added): (bool, &[String]),
    mut children: Vec<Child>,
) -> Result<Children, Said> {
    children.sort_by_key(|child| child.depth);
    let mut counted = Children::default();
    let mut restored = HashSet::new();
    // 没有补回来的 → 为什么。
    let mut lost: BTreeMap<String, String> = BTreeMap::new();
    for child in children {
        if added.contains(&child.id) {
            match before {
                true => counted.reimported += 1,
                false => counted.together += 1,
            }
        } else if restored.contains(&child.id) {
            // 跟着它的父会话一起恢复的，数过了。
        } else if owner(root, &child.id) != Owner::Gone {
            counted.before += 1;
        } else if owner(root, &child.parent) != Owner::Ours {
            // 父会话没有补回来：它派的不单独补，不然会留下一个找不到父会话的。
            let why = lost.get(&child.parent).cloned();
            lost.insert(child.id, why.unwrap_or_else(|| "no_parent".to_string()));
        } else {
            let id = child.id.clone();
            match bring_back(core, root, (stage, exported), child)? {
                Ok(Back::Restored(ids)) => {
                    counted.restored += ids.len() as u64;
                    restored.extend(ids);
                }
                Ok(Back::Imported(unwritten)) => {
                    counted.reimported += 1;
                    counted.unwritten += unwritten;
                }
                Err(code) => drop(lost.insert(id, code)),
            }
        }
    }
    counted.lost = lost.into_values().collect();
    Ok(counted)
}

/// 把不在了的 `child` 补回来（父会话在，是迁移程序导的）：还在回收处里的恢复，没有了的重新导入。补不回来的交回代码。
fn bring_back(
    core: &mut dyn Core,
    root: &DataRoot,
    (stage, exported): (&Stage, &str),
    mut child: Child,
) -> Result<Result<Back, String>, Said> {
    if trashed(root, &child.id) {
        match core.call("trash.restore", json!({"session": child.id})) {
            Ok(back) => {
                let ids = back["sessions"].as_array().into_iter().flatten();
                let ids = ids.filter_map(|id| id.as_str().map(str::to_string));
                return Ok(Ok(Back::Restored(ids.collect())));
            }
            Err(said) if fatal(&said) => return Err(said),
            Err(said) if trashed(root, &child.id) => return Ok(Err(said.code)),
            // 看过以后，核心的过期清理正好删掉了它：和没有了的一样。
            Err(_) => {}
        }
    }
    // `cause` 写着它是父会话的哪个任务（`<父会话>/j1`）。父会话的日志里没有这个任务的（0.1.4 迁的）不写：父会话以后自己派的头一个任务
    // 也叫 `j1`，两个会混在一起。
    if let Some(first) = child.events.first_mut().and_then(Value::as_object_mut) {
        match job(root, &child.parent, &child.id) {
            Some(job) => first.insert("cause".into(), json!(format!("{}/{job}", child.parent))),
            None => first.remove("cause"),
        };
    }
    let Ok(bundle) = stage.bundle(&child.id, &child.events, exported) else {
        return Ok(Err("bundle".to_string()));
    };
    let path = std::path::absolute(&bundle).unwrap_or(bundle);
    match core.call(
        "session.import",
        json!({"path": path.display().to_string(), "archive": true}),
    ) {
        Ok(_) => {
            let unwritten = child.kept.map_or(0, |kept| kept.write(stage));
            Ok(Ok(Back::Imported(unwritten)))
        }
        Err(said) if fatal(&said) => Err(said),
        Err(said) => Ok(Err(said.code)),
    }
}

/// 会话 `parent` 的日志里，派出子会话 `child` 的那个任务的编号。没有记过的、日志读不出来的是 `None`。
fn job(root: &DataRoot, parent: &str, child: &str) -> Option<String> {
    let dir = root.session_dir(&SessionId::parse(parent).ok()?);
    let child = SessionId::parse(child).ok()?;
    let mut found = None;
    let read = read_range_only(&dir, Seq::FIRST, None, &["tool.result"], |events| {
        found = events
            .iter()
            .filter_map(|event| match &event.body {
                Body::ToolResult(result) => Some(&result.effects),
                _ => None,
            })
            .flatten()
            .find_map(|effect| match effect {
                Effect::JobStarted(started) if started.session.as_ref() == Some(&child) => {
                    Some(started.job.to_string())
                }
                _ => None,
            });
        if found.is_some() {
            Flow::Stop
        } else {
            Flow::Go
        }
    });
    read.ok().and(found)
}
