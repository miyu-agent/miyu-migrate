//! 一个会话（连同它的子代理会话）：附件、工具的附带放进暂存、拼事件、打成一个包、`session.import {archive: true}`（细则第一节第
//! 4、14、15 条）。本机会话导进去以后，附件、工具输出的全文和产物落成会话附件目录里的文件，默认工作区建好，再转成能接着聊的
//! （[`going_on`]，施工 MG-24）。以前导过、那时写法不一样的（核心回 `session_exists`）留着原来的日志，照样转；日志里没有工作目录的换到旧版
//! 最后干活的目录（施工 MG-25）；子代理会话不在了的补回来（[`children`]，施工 MG-26）。你在新版里删掉了主会话的，整组都不导、不恢复。

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde_json::json;

use miyu_client::places::DataRoot;
use miyu_kernel::id::SessionId;

use crate::core::{Core, Said};
use crate::layout::Layout;

use super::children::{self, Children};
use super::events::{Attached, Built, Child, Head, Local, Media, Piece, build};
use super::extras::{Extras, For, Raw};
use super::going_on::{self, Owner, Talk};
use super::ids;
use super::kept::Kept;
use super::old::{Attachment, Session, Turn};
use super::said::Who;
use super::snapshot::Snapshot;
use super::stage::{Stage, StageError};

/// 要导的一个会话。
#[derive(Debug, Clone)]
pub struct Job {
    /// 旧会话（被挤出的轮兜底的那个是拼出来的）。
    pub session: Session,
    /// 照先后排好的轮（会话库剩下的和拼回来的已经归并，插话已经并进 `followups`）。
    pub turns: Vec<Turn>,
    /// 人说的话的附件。
    pub attachments: Vec<Attachment>,
    /// 工具的附带、提问。
    pub extras: Extras,
    /// 场所：`local`、`qq:<机器人>:<种类>:<号>`。
    pub venue: String,
    /// 说话的是谁。
    pub who: Owned,
    /// 算新编号用的：会话库（或者被挤出的库）相对旧根的路径。
    pub source: String,
    /// 子代理会话：父会话的旧编号、深度。主会话是 `None`。
    pub parent: Option<(String, u64)>,
    /// 子代理会话（连孙代理，都在这一个包里）。
    pub children: Vec<Job>,
    /// 最后一次干活的目录，还在的才有（[`workplace`]）；没有的照新会话的默认工作区。
    pub cwd: Option<String>,
}

/// 没有名字、派它的那次调用也没写标题的子代理会话，任务的标题写它。
const SUBAGENT: &str = "子代理";

/// [`Who`] 的自有版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owned {
    /// 本机的人。
    Person,
    /// 私聊的对方。
    Private(String),
    /// 群（机器人的号）。
    Group(String),
}

impl Owned {
    fn who(&self) -> Who<'_> {
        match self {
            Owned::Person => Who::Person,
            Owned::Private(peer) => Who::Private(peer),
            Owned::Group(bot) => Who::Group(bot),
        }
    }
}

impl Job {
    /// 新编号：旧会话的创建时刻、会话库的位置、旧编号算出来。
    pub fn id(&self) -> String {
        id_of(&self.session, &self.source)
    }
}

/// 会话 `session`（在 `source` 那个库里）的新编号。
pub fn id_of(session: &Session, source: &str) -> String {
    let created = ids::parse(&session.created_at).map_or(0, |at| {
        u64::try_from(at.as_millisecond()).unwrap_or_default()
    });
    ids::session_id(created, source, &session.id)
}

/// 导进去的一个会话。
pub struct Placed {
    /// 以前就导过。
    pub before: bool,
    /// 现在能不能接着聊。
    pub talk: Talk,
    /// 以前导的、日志里没有工作目录的，这一次没换到该在的目录：一个会话（主会话或者子会话）一条核心的代码。
    pub unmoved: Vec<String>,
    /// 子代理会话各是怎么样的。
    pub children: Children,
    /// 拼了什么，子会话的条数加在一起。
    pub built: Built,
}

/// 导一个会话和它的子会话，能接着聊的转成能接着聊的。迁不成的交回为什么（一个短词，不带内容），连接断了的交回 [`Said`]。
pub fn one(
    core: &mut dyn Core,
    (root, copy): (&DataRoot, &Layout),
    job: &Job,
    (stage, snapshot, persona): (&Stage, &Snapshot, Option<&str>),
) -> Result<Result<Placed, String>, Said> {
    let id = job.id();
    // 你在新版里删掉的，还在回收处里：连它的子代理会话都不恢复。先看好，不问核心：回收处里那一份和这一次拼的一样的，`session.import` 会把
    // 整组导回来。
    if going_on::owner(root, &id) == Owner::Gone && going_on::trashed(root, &id) {
        return Ok(Err("deleted".to_string()));
    }
    if stage.put(&snapshot.bytes).is_err() {
        return Ok(Err("stage".to_string()));
    }
    let mut sessions = Vec::new();
    let mut total = Built::default();
    // 照 `sessions` 的先后，一个会话一格。
    let mut files = Vec::new();
    let mut parents = Vec::new();
    let mut places = HashMap::new();
    let numbers = numbers(job);
    // 场所会话只看不聊，照旧写：附件只放 blob 库，开头写死。
    let here = job.venue == "local";
    let own = SessionId::parse(&id)
        .ok()
        .map(|id| root.session_workspace(&id));
    for one in std::iter::once(job).chain(job.children.iter()) {
        let mut kept = here.then(|| Kept::new(root, &one.id())).flatten();
        let attached = attach(copy, stage, one, kept.as_mut());
        files.push(kept);
        let place = one.cwd.clone().or_else(|| job.cwd.clone());
        places.insert(one.id(), place.clone());
        let local = here.then(|| Local {
            opened: snapshot.created.clone(),
            cwd: place
                .or_else(|| own.as_ref().map(|own| own.to_string_lossy().into_owned()))
                .unwrap_or_default(),
            workspace_from: one.parent.is_some().then(|| id.clone()),
            job: numbers.get(one.session.id.as_str()).cloned(),
            children: tasks(job, &one.session.id, &numbers),
        });
        let parent = one
            .parent
            .as_ref()
            .map(|(old, depth)| (id_of(&parent_of(job, old), &one.source), *depth));
        let head = Head {
            venue: &one.venue,
            policy: &snapshot.hash,
            persona,
            who: one.who.who(),
            parent: parent.as_ref().map(|(id, depth)| (id.as_str(), *depth)),
            local: local.as_ref(),
        };
        let mut built = build(&head, &one.session, &one.turns, &attached);
        let raws: usize = one.extras.tools.values().map(Vec::len).sum();
        built.unplaced = (raws as u64).saturating_sub(built.tool_blocks);
        add(&mut total, &built);
        sessions.push((one.id(), built.events));
        parents.push(parent);
    }
    let exported = ids::parse(&job.session.updated_at)
        .map_or_else(|| ids::at(jiff::Timestamp::UNIX_EPOCH), ids::at);
    let bundle = match stage.bundle_all(&sessions, &exported) {
        Ok(bundle) => bundle,
        Err(StageError::Event(seq, _)) => return Ok(Err(format!("bad-event-{seq}"))),
        Err(StageError::Ledger(seq, _)) => return Ok(Err(format!("ledger-{seq}"))),
        Err(_) => return Ok(Err("bundle".to_string())),
    };
    let path = std::path::absolute(&bundle).unwrap_or(bundle);
    let (before, added) = match core.call(
        "session.import",
        json!({"path": path.display().to_string(), "archive": true}),
    ) {
        Ok(imported) => {
            // 会话目录这时才有。写不进的不算没导成：字、调用都在，数出来写进报告。
            total.unwritten = files.iter().flatten().map(|kept| kept.write(stage)).sum();
            if here && let Some(own) = &own {
                // 新会话的默认工作区是造会话时建的；没有它，接着聊时命令没有地方跑。
                total.unwritten += u64::from(fs::create_dir_all(own).is_err());
            }
            let listed = |key: &str| {
                let ids = imported[key].as_array().into_iter().flatten();
                let ids = ids.filter_map(|id| id.as_str().map(str::to_string));
                ids.collect::<Vec<String>>()
            };
            (listed("present").contains(&id), listed("sessions"))
        }
        Err(said) if going_on::fatal(&said) => return Err(said),
        // 以前导过，日志和这一次拼的不一样：迁移程序的写法、核心的策略快照后来变了，旧版里后来又说了话。留着原来的。
        Err(said) if said.code == "session_exists" => match going_on::owner(root, &id) {
            Owner::Ours => {
                total = Built {
                    turns: total.turns,
                    attachments: total.attachments,
                    ..Built::default()
                };
                (true, Vec::new())
            }
            // 主会话在回收处里也没有了，它的一个子会话还在那里、和这一次拼的对不上：也是你删掉的。
            Owner::Gone => return Ok(Err("deleted".to_string())),
            Owner::Other => return Ok(Err(format!("import-{}", said.code))),
        },
        Err(said) => return Ok(Err(format!("import-{}", said.code))),
    };
    let ids: Vec<String> = sessions.iter().map(|(id, _)| id.clone()).collect();
    // 主会话没有父会话，不在里面。
    let kids = sessions.into_iter().zip(files).zip(parents);
    let kids = kids.filter_map(|(((id, events), kept), parent)| {
        let (parent, depth) = parent?;
        Some(children::Child {
            id,
            parent,
            depth,
            events,
            kept,
        })
    });
    let children = children::settle(
        core,
        root,
        (stage, &exported),
        (before, &added),
        kids.collect(),
    )?;
    total.unwritten += children.unwritten;
    let mut unmoved = Vec::new();
    let talk = match here {
        true => {
            let talk = going_on::go_on(core, root, &ids)?;
            // 这一次才导的不用看：日志第一条就写着目录。
            if before
                && talk != Talk::NotOurs
                && let Some(own) = &own
            {
                for id in ids.iter().filter(|id| going_on::unplaced(root, id)) {
                    let cwd = places.get(id).and_then(Option::as_deref);
                    unmoved.extend(going_on::settle(core, id, cwd, own)?.err());
                }
            }
            talk
        }
        false => Talk::ReadOnly,
    };
    Ok(Ok(Placed {
        before,
        talk,
        unmoved,
        children,
        built: total,
    }))
}

/// 这个包里每个子代理会话（旧编号）的任务编号：同新版的写法，主会话派的是 `j1`、`j2`，`j1` 派的是 `j1.1`。
fn numbers(job: &Job) -> HashMap<&str, String> {
    let mut numbers = HashMap::new();
    let mut open = vec![(job.session.id.as_str(), String::new())];
    while let Some((parent, own)) = open.pop() {
        for (n, child) in spawned(job, parent).enumerate() {
            let number = match own.is_empty() {
                true => format!("j{}", n + 1),
                false => format!("{own}.{}", n + 1),
            };
            open.push((&child.session.id, number.clone()));
            numbers.insert(child.session.id.as_str(), number);
        }
    }
    numbers
}

/// `parent`（旧编号）直接派的子代理会话。
fn spawned<'a>(job: &'a Job, parent: &'a str) -> impl Iterator<Item = &'a Job> {
    job.children.iter().filter(move |child| {
        child
            .parent
            .as_ref()
            .is_some_and(|(direct, _)| direct == parent)
    })
}

/// `parent`（旧编号）直接派的，写成任务要的几样。
fn tasks(job: &Job, parent: &str, numbers: &HashMap<&str, String>) -> Vec<Child> {
    spawned(job, parent)
        .filter_map(|child| {
            let name = child.session.name.trim();
            Some(Child {
                old: child.session.id.clone(),
                id: child.id(),
                job: numbers.get(child.session.id.as_str())?.clone(),
                title: if name.is_empty() { SUBAGENT } else { name }.to_string(),
            })
        })
        .collect()
}

/// 这几轮最后一次干活的目录：接着聊还在那里干活。不是绝对路径的、不在了的、在旧数据根 `original` 或者新数据根 `new` 里的（旧版自己的
/// 工作目录）不算，交回 `None`，照新会话的默认工作区。
pub fn workplace(turns: &[Turn], original: &Path, new: &Path) -> Option<String> {
    let last = turns
        .iter()
        .rev()
        .filter_map(|turn| turn.workspace.as_deref())
        .find(|dir| !dir.trim().is_empty())?;
    let dir = Path::new(last);
    (dir.is_absolute() && !dir.starts_with(original) && !dir.starts_with(new) && dir.is_dir())
        .then(|| last.to_string())
}

/// 子会话 `old`（旧编号）的父会话：主会话或者另一个子会话。找不到的当是主会话（排的时候已经核过）。
fn parent_of(job: &Job, old: &str) -> Session {
    std::iter::once(job)
        .chain(job.children.iter())
        .find(|one| one.session.id == old)
        .map_or_else(|| job.session.clone(), |one| one.session.clone())
}

fn add(total: &mut Built, built: &Built) {
    total.turns += built.turns;
    total.summaries += built.summaries;
    total.checkpoints += built.checkpoints;
    total.attachments += built.attachments;
    total.replay_only += built.replay_only;
    total.evicted += built.evicted;
    total.unknown += built.unknown;
    total.tool_blocks += built.tool_blocks;
    total.questions += built.questions;
    total.unplaced += built.unplaced;
}

/// 一个会话接在别处的块：附件、工具的附带放进暂存的 blob 库。要落成文件的会话（`kept`）给它们定好名字，块里带上路径。
fn attach(copy: &Layout, stage: &Stage, job: &Job, mut kept: Option<&mut Kept>) -> Attached {
    let mut attached = Attached {
        questions: job.extras.questions.clone(),
        ..Attached::default()
    };
    for attachment in &job.attachments {
        if let Some(mut one) =
            bytes(copy, attachment).and_then(|bytes| put(stage, attachment, &bytes))
        {
            one.path = kept
                .as_deref_mut()
                .map(|kept| kept.place(&one.name, &one.blob));
            attached
                .user
                .entry(attachment.turn.clone())
                .or_default()
                .push(one);
        }
    }
    // 照编号的先后：给文件定名字时，同名的谁先谁后每次跑都一样，重跑拼出来的日志才一样。
    let mut keys: Vec<&(String, String)> = job.extras.tools.keys().collect();
    keys.sort();
    for key in keys {
        let pieces = job.extras.tools[key]
            .iter()
            .map(|raw| piece(stage, raw, kept.as_deref_mut()))
            .collect();
        attached.tools.insert(key.clone(), pieces);
    }
    attached
}

/// 工具的一样附带：图、文件；没有字节、放不进的写一块字说没迁过来。
///
/// 要落成文件的会话（`kept`）接着聊得下去，照旧版给谁看的分（[`For`]）：给人看的图画给人看、不发给模型；产物、溢出的全文落成文件，
/// 只写路径，AI 要看自己去读。照旧接成图、文件块的话，它们会整份跟着每次请求发出去（文本文件一份最多 64 KiB），旧版没有这样发过。
fn piece(stage: &Stage, raw: &Raw, kept: Option<&mut Kept>) -> Piece {
    let Some(blob) = raw.bytes.as_deref().and_then(|bytes| stage.put(bytes).ok()) else {
        return Piece::Block(
            json!({"type": "text", "text": format!("[旧版图片：{}，没有迁过来]", raw.name)}),
        );
    };
    let size = raw
        .image
        .then(|| {
            raw.bytes
                .as_deref()
                .and_then(|bytes| imagesize::blob_size(bytes).ok())
        })
        .flatten()
        .map(|size| (size.width as u64, size.height as u64))
        .filter(|(width, height)| *width > 0 && *height > 0);
    let bytes = raw.bytes.as_deref().map_or(0, <[u8]>::len);
    let mut media = Media {
        blob,
        name: raw.name.clone(),
        media_type: if raw.media_type.trim().is_empty() {
            "application/octet-stream".to_string()
        } else {
            raw.media_type.clone()
        },
        size,
        path: None,
    };
    let Some(kept) = kept else {
        return Piece::Block(super::said::block(&media));
    };
    match (raw.to, size) {
        (For::Model, _) => {
            media.path = Some(kept.place(&media.name, &media.blob));
            Piece::Block(super::said::block(&media))
        }
        (For::Person, Some((width, height))) => Piece::Sent(json!({
            "blob": media.blob,
            "name": media.name,
            "media_type": media.media_type,
            "width": width,
            "height": height,
        })),
        (For::Person | For::Path, _) => Piece::Block(json!({
            "type": "path",
            "name": media.name,
            "path": kept.place(&media.name, &media.blob),
            "size": bytes,
        })),
    }
}

/// 附件的字节：库里的，或者 `state/attachments/<编号>/<文件名>`。都没有的是 `None`。
fn bytes(copy: &Layout, attachment: &Attachment) -> Option<Vec<u8>> {
    if let Some(data) = &attachment.data {
        return Some(data.clone());
    }
    let name = Path::new(&attachment.file_name).file_name()?;
    fs::read(
        copy.state()
            .join("attachments")
            .join(&attachment.id)
            .join(name),
    )
    .ok()
}

/// 附件放进暂存的 blob 库：图片认得出大小的写成图片。
fn put(stage: &Stage, attachment: &Attachment, bytes: &[u8]) -> Option<Media> {
    let blob = stage.put(bytes).ok()?;
    let size = (attachment.kind == "image")
        .then(|| imagesize::blob_size(bytes).ok())
        .flatten()
        .map(|size| (size.width as u64, size.height as u64))
        .filter(|(width, height)| *width > 0 && *height > 0);
    let media_type = if attachment.mime.trim().is_empty() {
        "application/octet-stream".to_string()
    } else {
        attachment.mime.trim().to_string()
    };
    Some(Media {
        blob,
        name: attachment.file_name.clone(),
        media_type,
        size,
        path: None,
    })
}
