//! 本机会话导进去以后转成能接着聊的（施工 MG-24 下）。
//!
//! 照旧先导成只读存档、再调 `session.unarchive`：直接导成普通会话的话，旧版的对话会从头被整理成记忆，而旧版的记忆另外迁过了；转的
//! 办法里核心只从转的那一刻以后整理。QQ 的场所会话不转，见 [`Talk::ReadOnly`]。
//!
//! 转不成的不算没导成：会话在新版里，能看、能搜，重新跑一次迁移会再转一次。
//!
//! 0.1.4 和更早的版本没有把工作目录写进日志，以前迁的转过来以后另换到该在的目录（[`settle`]）。只换这一次转的：转过来以后目录归你管。

use std::fs;
use std::path::Path;

use serde_json::json;

use miyu_client::places::DataRoot;
use miyu_kernel::id::SessionId;
use miyu_store::bundle;

use crate::core::{Core, Said};

/// 迁移程序打的包，清单的 `miyu` 写的是 `miyu-migrate <版本>`（[`super::stage`]），核心导的时候记进会话目录的标记里。
const OURS: &str = "miyu-migrate ";

/// 一个会话现在能不能接着聊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Talk {
    /// 这一次转成了能接着聊的。
    Converted,
    /// 本来就能接着聊（以前转过的），什么都没做。
    Already,
    /// QQ 的场所会话，一直是只读存档。
    ReadOnly,
    /// 核心太旧，没有 `session.unarchive`：现在是只读存档。
    TooOld,
    /// 核心没转成（它的代码）：现在是只读存档。
    Stuck(String),
    /// 编号、内容都对得上，可是不是迁移程序导进去的（例如你从别处导入的存档）：不动它。
    NotOurs,
}

/// [`go_on`] 做了什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Went {
    /// 主会话现在能不能接着聊。
    pub talk: Talk,
    /// 这一次真从存档转过来的几个（主会话、子会话的新编号）。
    pub converted: Vec<String>,
}

/// 新版里编号是 `id` 的会话是谁的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// 迁移程序导进去的。
    Ours,
    /// 有这个会话，不是迁移程序导进去的。
    Other,
    /// 没有这个会话：你在新版里删掉了。
    Gone,
}

/// 连接的毛病，不是核心拒的：后面的也问不了。
pub fn fatal(said: &Said) -> bool {
    matches!(
        said.code.as_str(),
        "io" | "disconnected" | "no_answer" | "unreachable"
    )
}

/// 看会话 `id` 是谁的。编号是照旧编号算出来的，撞不上别的会话；另照核心记的「从哪个包来」再核一遍，不是我们导的一律不碰。
pub fn owner(root: &DataRoot, id: &str) -> Owner {
    let Ok(session) = SessionId::parse(id) else {
        return Owner::Gone;
    };
    let dir = root.session_dir(&session);
    match bundle::marked(&dir) {
        Some(marker) if marker.miyu.starts_with(OURS) => Owner::Ours,
        _ if dir.is_dir() => Owner::Other,
        _ => Owner::Gone,
    }
}

/// 把一个包里的几个会话（主会话在头一个，后面是它的子代理会话）转成能接着聊的。核心转主会话时连子会话一起转；主会话早就转过、
/// 子会话还是存档的（例如这一次才补导进去的），子会话自己再转。不是存档的不问核心。
///
/// # Errors
///
/// 连接断了。
pub fn go_on(core: &mut dyn Core, root: &DataRoot, ids: &[String]) -> Result<Went, Said> {
    let archived = |id: &str| {
        SessionId::parse(id).is_ok_and(|session| bundle::archived(&root.session_dir(&session)))
    };
    let mut talk = match ids.first().map(|main| owner(root, main)) {
        Some(Owner::Ours) => Talk::Already,
        _ => {
            return Ok(Went {
                talk: Talk::NotOurs,
                converted: Vec::new(),
            });
        }
    };
    let were: Vec<&String> = ids
        .iter()
        .filter(|id| archived(id) && owner(root, id) == Owner::Ours)
        .collect();
    for id in &were {
        if !archived(id) {
            continue;
        }
        talk = match core.call("session.unarchive", json!({"session": id})) {
            Ok(_) => Talk::Converted,
            Err(said) if fatal(&said) => return Err(said),
            Err(said) if said.code == "unknown_method" => Talk::TooOld,
            Err(said) => Talk::Stuck(said.code),
        };
        if talk != Talk::Converted {
            break;
        }
    }
    Ok(Went {
        talk,
        converted: were
            .into_iter()
            .filter(|id| !archived(id))
            .cloned()
            .collect(),
    })
}

/// 把这一次转过来的会话 `id` 换到该在的目录，定法和新迁的一样：最后干活的目录 `cwd`（[`super::import::workplace`] 挑过的），没有的用会话
/// 自己的默认工作区 `own`，先建好。核心不收 `cwd` 的（挑过以后才不在了的、经链接落在数据根里的）也用默认工作区；太宽的核心照用。和现在
/// 一样的核心什么都不记。换不成的交回核心的代码：会话照样能接着聊。
///
/// # Errors
///
/// 连接断了。
pub fn settle(
    core: &mut dyn Core,
    id: &str,
    cwd: Option<&str>,
    own: &Path,
) -> Result<Result<(), String>, Said> {
    if let Some(cwd) = cwd {
        match core.call("session.set_workspace", json!({"session": id, "cwd": cwd})) {
            Ok(_) => return Ok(Ok(())),
            Err(said) if fatal(&said) => return Err(said),
            Err(said)
                if matches!(
                    said.code.as_str(),
                    "path_unreadable" | "not_a_directory" | "path_forbidden"
                ) => {}
            Err(said) => return Ok(Err(said.code)),
        }
    }
    // 建不成的核心会说读不了。
    drop(fs::create_dir_all(own));
    let own = own.to_string_lossy();
    match core.call("session.set_workspace", json!({"session": id, "cwd": own})) {
        Ok(_) => Ok(Ok(())),
        Err(said) if fatal(&said) => Err(said),
        Err(said) => Ok(Err(said.code)),
    }
}
