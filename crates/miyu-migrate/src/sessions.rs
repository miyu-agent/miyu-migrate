//! 会话（细则第一节，施工 MG-3）：旧会话库里管理员的会话一个一个打成原始包、经 `session.import {archive: true}` 导进新版，本机的再
//! 经 `session.unarchive` 转成能接着聊的（[`going_on`]，施工 MG-24）。
//! 本机会话（MG-3 上）、QQ 场所会话（MG-3 中：私聊照原样，群的一轮照每行开头的号拆）；被挤出上下文的轮拼回原来的会话
//! （[`evicted`]），原来的会话不在了的照人格归进一个兜底的本机存档。工具出的图、内嵌媒体、产物、溢出、提问、插话、只有展示转录的
//! 轮、子代理会话（作子会话，和主会话一个包，MG-3 下）。一次性的 `ask`、成员的不迁，别的平台的整会话留在压缩包里，都在报告里
//! 数出来。
//!
//! 新编号由旧编号算出来（[`ids::session_id`]），重跑时导入回 `present`，不重复。
//!
//! 本机会话的日志写成接得下去的样子（施工 MG-24）：旧版最新的那份摘要写成压缩检查点（[`checkpoint`]），接着聊时的上下文同旧版当时的；
//! QQ 的场所会话一直是只读存档。
//!
//! 重跑时主会话还在、子代理会话却不在了的（旧版本的核心误移进了回收处），补回来（[`children`]，施工 MG-26）。

mod calls;
mod checkpoint;
mod children;
mod events;
pub mod evicted;
mod extras;
mod going_on;
pub mod group;
pub mod ids;
mod import;
mod kept;
mod old;
mod rounds;
mod said;
mod snapshot;
mod stage;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use miyu_client::places::DataRoot;

use crate::core::{Core, Said};
use crate::layout::Layout;
use crate::personas::{Mapped, Target};
use crate::report::{Item, Skip, Status};
use crate::words::Language;
use crate::words::sessions::Sessions;

pub use children::Children;
pub use events::{Attached, Built, Child, Head, Local, Media, Piece, build};
pub use extras::{Extras, For, Raw};
pub use going_on::Talk;
pub use import::{Job, Owned, Placed};
pub use old::{Attachment, Binding, Db, NEWEST, Session, Turn};
pub use said::Who;
pub use snapshot::{Snapshot, borrow};
pub use stage::{Stage, StageError};

/// 迁了多少。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counted {
    /// 导进去（新的、早就在的）几个会话。
    pub sessions: u64,
    /// 其中早就在的（重跑）。
    pub present: u64,
    /// 几轮。
    pub turns: u64,
    /// 跳过的摘要行：作废的、空的、场所会话的。
    pub summaries: u64,
    /// 最新的摘要写成的压缩检查点。
    pub checkpoints: u64,
    /// 其中能接着聊的本机会话。
    pub ready: u64,
    /// 其中以前导成了只读存档、这一次转成能接着聊的。
    pub converted: u64,
    /// 以前导的、日志里没有工作目录的里面，没换到该在的目录的会话（连子会话）；核心的代码在 `unmoved_codes`。
    pub unmoved: u64,
    /// 没换成目录时核心的代码。
    pub unmoved_codes: BTreeSet<String>,
    /// 其中核心太旧、转不了的，现在是只读存档。
    pub too_old: u64,
    /// 其中核心没转成的，现在是只读存档；核心的代码在 `stuck_codes`。
    pub stuck: u64,
    /// 没转成时核心的代码。
    pub stuck_codes: BTreeSet<String>,
    /// 其中 QQ 的场所会话：一直是只读存档。
    pub venues: u64,
    /// 你在新版里删掉过、没有恢复的（不在 `sessions` 里）。
    pub deleted: u64,
    /// 附件。
    pub attachments: u64,
    /// 只有展示转录、工具细节没导的轮。
    pub replay_only: u64,
    /// 拼回来的被挤出的轮。
    pub evicted: u64,
    /// 群里拆不出号的话。
    pub unknown: u64,
    /// 工具结果后面接的图、文件。
    pub tool_blocks: u64,
    /// 提问。
    pub questions: u64,
    /// 和主会话一起、头一次作子会话导进去的子代理会话。
    pub children: u64,
    /// 以前就作子会话迁移过、还在的子代理会话。
    pub children_before: u64,
    /// 以前被误移进回收处、这一次恢复的子代理会话。
    pub restored: u64,
    /// 主会话还在、自己不在了，这一次重新导入的子代理会话。
    pub reimported: u64,
    /// 不在了、这一次没有补回来的子代理会话；核心的代码在 `lost_codes`。
    pub lost: u64,
    /// 没有补回来时核心的代码。
    pub lost_codes: BTreeSet<String>,
    /// 工具的附带对不上调用、没接上的。
    pub unplaced: u64,
    /// 没写成的文件、没建成的工作区。
    pub unwritten: u64,
}

/// 迁会话：读 `copy`（解出来的副本，旧根原来在 `original`）的会话库，人格照 `mapped`，暂存在 `stage`，导进 `core`（数据根 `root`：借快照时读它的
/// blob 库）。交回报告的一项。
///
/// # Errors
///
/// 连接断了（别的核心拒绝只挡那一个会话，写进报告）。
pub fn migrate(
    core: &mut dyn Core,
    root: &DataRoot,
    (copy, original): (&Layout, &Path),
    mapped: &[Mapped],
    stage: &Path,
    language: Language,
) -> Result<Item, Said> {
    let words = crate::words::sessions::sessions(language);
    let path = copy.conversation_db();
    let source = path
        .strip_prefix(&copy.root)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/");
    let mut item = Item {
        what: "sessions".to_string(),
        status: Status::Migrated,
        source: source.clone(),
        format: words.format.to_string(),
        migrated: 0,
        skipped: Vec::new(),
        target: Some("session.import, session.unarchive".to_string()),
        note: None,
    };
    if !path.is_file() {
        item.status = Status::Skipped;
        item.note = Some(words.none.to_string());
        return Ok(item);
    }
    let db = match Db::open(&path).and_then(|db| Ok((db.sessions()?, db.bindings()?, db))) {
        Ok((sessions, bindings, db)) if db.version <= NEWEST => (sessions, bindings, db),
        Ok((_, _, db)) => {
            return Ok(archived(item, (words.too_new)(db.version, NEWEST)));
        }
        Err(error) => return Ok(archived(item, (words.unreadable)(&error.to_string()))),
    };
    let (sessions, bindings, db) = db;
    let stage = match Stage::new(stage) {
        Ok(stage) => stage,
        Err(error) => return Ok(archived(item, (words.no_stage)(&error.to_string()))),
    };
    let (jobs, unreadable) = plan(
        (copy, original, root.path()),
        &source,
        &db,
        (&sessions, &bindings),
        &mut item.skipped,
    );
    let personas: HashMap<&str, Option<Target>> = mapped
        .iter()
        .map(|row| (row.old.as_str(), row.target()))
        .collect();
    let mut snapshots: HashMap<Option<String>, Snapshot> = HashMap::new();
    let mut counted = Counted::default();
    let mut unmapped = 0u64;
    for job in &jobs {
        let scope = if job.session.persona.is_empty() {
            "default"
        } else {
            job.session.persona.as_str()
        };
        // 没映射上的照样导成无人格，另外数出来。
        let target = personas.get(scope).copied().flatten();
        if target.is_none() {
            unmapped += 1;
        }
        let persona = match target {
            Some(Target::Persona(id)) => Some(id.to_string()),
            Some(Target::NoPersona) | None => None,
        };
        let snapshot = match snapshots.get(&persona) {
            Some(snapshot) => snapshot.clone(),
            None => {
                let borrowed = borrow(core, root, persona.as_deref())?;
                snapshots.insert(persona.clone(), borrowed.clone());
                borrowed
            }
        };
        match import::one(
            core,
            (root, copy),
            job,
            (&stage, &snapshot, persona.as_deref()),
        )? {
            Ok(Placed {
                before,
                talk,
                unmoved,
                children,
                built,
            }) => {
                counted.unmoved += unmoved.len() as u64;
                counted.unmoved_codes.extend(unmoved);
                counted.sessions += 1;
                counted.present += u64::from(before);
                match talk {
                    Talk::Converted => {
                        counted.ready += 1;
                        counted.converted += u64::from(before);
                    }
                    Talk::Already => counted.ready += 1,
                    Talk::ReadOnly => counted.venues += 1,
                    Talk::TooOld => counted.too_old += 1,
                    Talk::Stuck(code) => {
                        counted.stuck += 1;
                        counted.stuck_codes.insert(code);
                    }
                    Talk::NotOurs => {}
                }
                counted.turns += built.turns;
                counted.summaries += built.summaries;
                counted.checkpoints += built.checkpoints;
                counted.attachments += built.attachments;
                counted.replay_only += built.replay_only;
                counted.evicted += built.evicted;
                counted.unknown += built.unknown;
                counted.tool_blocks += built.tool_blocks;
                counted.questions += built.questions;
                counted.unplaced += built.unplaced;
                counted.unwritten += built.unwritten;
                counted.children += children.together;
                counted.children_before += children.before;
                counted.restored += children.restored;
                counted.reimported += children.reimported;
                counted.lost += children.lost.len() as u64;
                counted.lost_codes.extend(children.lost);
            }
            Err(why) => {
                counted.deleted += u64::from(why == "deleted");
                item.skipped.push(skip(&job.session.id, &why));
            }
        }
    }
    item.migrated = counted.sessions;
    if !item.skipped.is_empty() || !unreadable.is_empty() {
        item.status = Status::Partial;
    }
    let mut text = note(&counted, unmapped, words);
    if counted.stuck > 0 {
        let codes: Vec<String> = counted.stuck_codes.iter().cloned().collect();
        text.push((words.stuck)(counted.stuck, &language.list(&codes)));
    }
    if counted.unmoved > 0 {
        let codes: Vec<String> = counted.unmoved_codes.iter().cloned().collect();
        text.push((words.unmoved)(counted.unmoved, &language.list(&codes)));
    }
    if counted.lost > 0 {
        let codes: Vec<String> = counted.lost_codes.iter().cloned().collect();
        text.push((words.lost)(counted.lost, &language.list(&codes)));
    }
    if !unreadable.is_empty() {
        text.push((words.evicted_unreadable)(
            unreadable.len(),
            &language.list(&unreadable),
        ));
    }
    item.note = Some(language.sentences(&text));
    Ok(item)
}

/// 排出要导的会话：会话库里该导的，被挤出的轮拼回去；原来的会话不在了的（或者是空的 `origin_session_id`），照人格归进一个兜底
/// 的本机存档。不导的记进 `skipped`。交回要导的，和读不了的被挤出的库（scope）。
fn plan(
    (copy, original, new): (&Layout, &Path, &Path),
    source: &str,
    db: &Db,
    (sessions, bindings): (&[Session], &HashMap<String, Binding>),
    skipped: &mut Vec<Skip>,
) -> (Vec<Job>, Vec<String>) {
    let personas = copy.state().join("personas");
    let (found, unreadable) = evicted::read_all(&personas);
    let mut evicted_of: HashMap<String, Vec<Turn>> = HashMap::new();
    let mut leftover: Vec<(String, Vec<Turn>)> = Vec::new();
    let known: HashMap<&str, &Session> =
        sessions.iter().map(|one| (one.id.as_str(), one)).collect();
    for (scope, by_origin) in found {
        let mut orphans = Vec::new();
        for (origin, turns) in by_origin {
            if known.contains_key(origin.as_str()) {
                evicted_of.entry(origin).or_default().extend(turns);
            } else {
                orphans.extend(turns);
            }
        }
        if !orphans.is_empty() {
            leftover.push((scope, orphans));
        }
    }
    let mut jobs = Vec::new();
    for session in sessions {
        let why = if !session.owner.is_empty() {
            Some("member".to_string())
        } else if session.kind == "ask" {
            Some("oneshot".to_string())
        } else if session.kind == "subagent" {
            // 子代理：排完主会话以后挂到它的根上（[`adopt`]）。
            continue;
        } else {
            match bindings.get(&session.id) {
                Some(binding) if binding.platform != "onebot" => {
                    Some(format!("platform-{}", binding.platform))
                }
                _ => None,
            }
        };
        if let Some(why) = why {
            skipped.push(skip(&session.id, &why));
            continue;
        }
        let (venue, who) = match bindings.get(&session.id) {
            Some(binding) => (
                format!(
                    "qq:{}:{}:{}",
                    binding.account, binding.kind, binding.conversation
                ),
                if binding.kind == "group" {
                    Owned::Group(binding.account.clone())
                } else {
                    Owned::Private(binding.conversation.clone())
                },
            ),
            None => ("local".to_string(), Owned::Person),
        };
        let (Ok(turns), Ok(attachments)) = (db.turns(&session.id), db.attachments(&session.id))
        else {
            skipped.push(skip(&session.id, "unreadable"));
            continue;
        };
        let turns = evicted::merge(turns, evicted_of.remove(&session.id).unwrap_or_default());
        let extras = Extras::read(db, &session.id, &copy.root, original);
        let turns = queue(turns, &extras, &who);
        jobs.push(Job {
            cwd: import::workplace(&turns, original, new),
            session: session.clone(),
            turns,
            attachments,
            extras,
            venue,
            who,
            source: source.to_string(),
            parent: None,
            children: Vec::new(),
        });
    }
    adopt(
        (copy, original, new),
        source,
        db,
        sessions,
        &mut jobs,
        skipped,
    );
    for (scope, turns) in leftover {
        let first = turns
            .first()
            .map(|turn| turn.user_timestamp.clone())
            .unwrap_or_default();
        let last = turns
            .last()
            .map(|turn| turn.user_timestamp.clone())
            .unwrap_or_default();
        jobs.push(Job {
            session: Session {
                id: format!("evicted:{scope}"),
                persona: scope.clone(),
                name: "旧版被挤出的对话".to_string(),
                kind: "user".to_string(),
                owner: String::new(),
                parent: None,
                created_at: first,
                updated_at: last,
                depth: 0,
            },
            turns,
            attachments: Vec::new(),
            extras: Extras::default(),
            venue: "local".to_string(),
            who: Owned::Person,
            source: format!("state/personas/{scope}/memory/evicted_context.db"),
            parent: None,
            children: Vec::new(),
            cwd: None,
        });
    }
    (jobs, unreadable)
}

/// 插话并进它那一轮（`followups`）：场所会话里交给模型的原文带着旧版的可信元数据，照它认号；本机的取给人看的字。
fn queue(mut turns: Vec<Turn>, extras: &Extras, who: &Owned) -> Vec<Turn> {
    for turn in &mut turns {
        for (shown, content) in extras.queued.get(&turn.id).into_iter().flatten() {
            let text = if *who == Owned::Person && !shown.trim().is_empty() {
                shown
            } else {
                content
            };
            turn.followups.push(text.clone());
        }
    }
    turns
}

/// 子代理会话挂到它的根（顺着 `parent_session_id` 往上找到的主会话）那个包里，作子会话：`parent` 是它直接的父会话，深度照
/// `sessions.depth`（v39 以前写的是 0，照往上几层算）。根不在要导的里面的（父会话没了、根是不导的）不导，报告里写
/// `orphan-subagent`。
fn adopt(
    (copy, original, new): (&Layout, &Path, &Path),
    source: &str,
    db: &Db,
    sessions: &[Session],
    jobs: &mut [Job],
    skipped: &mut Vec<Skip>,
) {
    let by_id: HashMap<&str, &Session> =
        sessions.iter().map(|one| (one.id.as_str(), one)).collect();
    for session in sessions
        .iter()
        .filter(|one| one.kind == "subagent" && one.owner.is_empty())
    {
        // 往上找根，顺便数几层；绕成圈的、断了的当找不到。
        let mut levels = 0u64;
        let mut at = session;
        let mut root = None;
        while let Some(parent) = at.parent.as_deref().and_then(|id| by_id.get(id)) {
            levels += 1;
            if levels > 16 {
                break;
            }
            if parent.kind != "subagent" {
                root = Some(parent.id.clone());
                break;
            }
            at = parent;
        }
        let Some(job) = root.and_then(|root| {
            jobs.iter_mut()
                .find(|job| job.session.id == root && job.parent.is_none())
        }) else {
            skipped.push(skip(&session.id, "orphan-subagent"));
            continue;
        };
        let (Ok(turns), Ok(attachments)) = (db.turns(&session.id), db.attachments(&session.id))
        else {
            skipped.push(skip(&session.id, "unreadable"));
            continue;
        };
        let depth = u64::try_from(session.depth)
            .ok()
            .filter(|depth| *depth > 0)
            .unwrap_or(levels);
        let extras = Extras::read(db, &session.id, &copy.root, original);
        let turns = queue(turns, &extras, &Owned::Person);
        job.children.push(Job {
            cwd: import::workplace(&turns, original, new),
            session: session.clone(),
            turns,
            attachments,
            extras,
            venue: "local".to_string(),
            who: Owned::Person,
            source: source.to_string(),
            parent: session.parent.clone().map(|parent| (parent, depth)),
            children: Vec::new(),
        });
    }
}

fn skip(key: &str, why: &str) -> Skip {
    Skip {
        key: key.to_string(),
        why: why.to_string(),
    }
}

fn archived(mut item: Item, note: String) -> Item {
    item.status = Status::Archived;
    item.note = Some(note);
    item
}

/// 给人看的几句：几轮、附件；以前就导过的、能接着聊的、只能看的；摘要写成了检查点的、跳过的；人格映射不上的；只有展示转录的轮。
fn note(counted: &Counted, unmapped: u64, words: &Sessions) -> Vec<String> {
    let mut note = vec![(words.turns)(counted.turns, counted.attachments)];
    for (n, say) in [
        (counted.present, words.present),
        (counted.converted, words.converted),
        (counted.ready, words.ready),
        (counted.too_old, words.too_old),
        (counted.venues, words.venues),
        (counted.deleted, words.deleted),
        (counted.checkpoints, words.checkpoints),
        (counted.summaries, words.summaries),
        (counted.children, words.children),
        (counted.children_before, words.children_before),
        (counted.restored, words.restored),
        (counted.reimported, words.reimported),
        (unmapped, words.unmapped),
        (counted.replay_only, words.replay_only),
        (counted.evicted, words.evicted),
        (counted.unknown, words.unknown),
        (counted.tool_blocks, words.tool_blocks),
        (counted.unplaced, words.unplaced),
        (counted.unwritten, words.unwritten),
        (counted.questions, words.questions),
    ] {
        if n > 0 {
            note.push(say(n));
        }
    }
    note
}

#[cfg(test)]
mod tests;
