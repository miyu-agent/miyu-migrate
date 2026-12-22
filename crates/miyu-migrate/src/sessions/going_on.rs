//! 本机会话导进去以后转成能接着聊的（施工 MG-24 下）。
//!
//! 照旧先导成只读存档、再调 `session.unarchive`：直接导成普通会话的话，旧版的对话会从头被整理成记忆，而旧版的记忆另外迁过了；转的
//! 办法里核心只从转的那一刻以后整理。QQ 的场所会话不转，见 [`Talk::ReadOnly`]。
//!
//! 转不成的不算没导成：会话在新版里，能看、能搜，重新跑一次迁移会再转一次。
//!
//! 0.1.4 和更早的版本没有把工作目录写进日志，能接着聊以后核心让它们在家目录里干活，所以另换到该在的目录（[`settle`]）。换不换看会话自己
//! 的日志（[`unplaced`]，施工 MG-25），不看是哪一次转的：你在新版里直接对它说话就转了的、上一次转了还没换就断线的，都在这一次换。日志里
//! 记过目录的归你管，不碰。

use std::fs;
use std::path::Path;

use serde_json::json;

use miyu_client::places::DataRoot;
use miyu_kernel::event::Body;
use miyu_kernel::id::{Seq, SessionId};
use miyu_store::bundle;
use miyu_store::log::{Flow, first_event, read_range_only};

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

/// 会话 `id` 在新版的回收处里。
pub fn trashed(root: &DataRoot, id: &str) -> bool {
    SessionId::parse(id)
        .is_ok_and(|session| root.trashed_sessions().join(session.as_str()).is_dir())
}

/// 会话 `id` 现在是只读存档。
fn archived(root: &DataRoot, id: &str) -> bool {
    SessionId::parse(id).is_ok_and(|session| bundle::archived(&root.session_dir(&session)))
}

/// 把一个包里的几个会话（主会话在头一个，后面是它的子代理会话）转成能接着聊的，交回主会话现在能不能接着聊。核心转主会话时连子会话
/// 一起转；主会话早就转过、子会话还是存档的（例如这一次才补回来的，[`super::children`]），子会话自己再转，不算主会话这一次转的。不是存档的
/// 不问核心。
///
/// # Errors
///
/// 连接断了。
pub fn go_on(core: &mut dyn Core, root: &DataRoot, ids: &[String]) -> Result<Talk, Said> {
    if ids.first().map(|main| owner(root, main)) != Some(Owner::Ours) {
        return Ok(Talk::NotOurs);
    }
    let mut talk = Talk::Already;
    for (n, id) in ids.iter().enumerate() {
        if !archived(root, id) || owner(root, id) != Owner::Ours {
            continue;
        }
        match core.call("session.unarchive", json!({"session": id})) {
            Ok(_) if n == 0 => talk = Talk::Converted,
            Ok(_) => {}
            Err(said) if fatal(&said) => return Err(said),
            Err(said) if said.code == "unknown_method" => return Ok(Talk::TooOld),
            Err(said) => return Ok(Talk::Stuck(said.code)),
        }
    }
    Ok(talk)
}

/// 会话 `id` 要不要换到该在的目录（[`settle`]）：迁移程序导进去的、已经能接着聊、日志里从来没有记过工作目录（[`placed`]）。
pub fn unplaced(root: &DataRoot, id: &str) -> bool {
    let Ok(session) = SessionId::parse(id) else {
        return false;
    };
    let dir = root.session_dir(&session);
    owner(root, id) == Owner::Ours && !bundle::archived(&dir) && !placed(&dir)
}

/// 会话目录 `dir` 里的日志记过工作目录：第一条 `session.created` 写了 `cwd`（0.1.5 起迁的都写），或者后面有 `session.workspace_changed`
/// （你自己换过的、[`settle`] 换过的）。`turn.started` 里也有 `cwd`，它抄的是会话那时的目录：没有记过的会话抄的是核心退到的家目录，不是你
/// 挑的，不算；你挑过的前面必有一条换目录的。
///
/// 先只读第一行，写了 `cwd` 的到这里就够了。没写的才往后读：一窗窗读、读过就放掉，回复、工具结果、模型请求的正文不解，只查是不是合法的
/// JSON，碰上头一条换目录的就停。读不出来的、有一行坏了的当记过：认不出你换没换过，宁可不碰。
fn placed(dir: &Path) -> bool {
    match first_event(dir).map(|event| event.body) {
        Ok(Body::SessionCreated(created)) if created.cwd.is_none() => {}
        _ => return true,
    }
    let mut moved = false;
    let read = read_range_only(
        dir,
        Seq::FIRST,
        None,
        &["session.workspace_changed"],
        |events| {
            moved = events
                .iter()
                .any(|event| matches!(event.body, Body::WorkspaceChanged(_)));
            if moved { Flow::Stop } else { Flow::Go }
        },
    );
    moved || read.is_err()
}

/// 把会话 `id`（[`unplaced`] 的）换到该在的目录，定法和新迁的一样：最后干活的目录 `cwd`（[`super::import::workplace`] 挑过的），没有的用会话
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
