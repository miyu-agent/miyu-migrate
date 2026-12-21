//! 一个旧会话拼成新版的事件（细则第一节第 7、10、11 条；外壳照核心 `kernel/events.md`）。这里只拼 JSON，读一遍、写成行交给
//! 核心的 crate（[`super::log`]），账本规矩由核心载入时再查一遍。
//!
//! 一轮：`message.user`（人说的字、附件）→ `turn.started` → 工具流每一轮一条 `message.assistant`，每个调用一条 `tool.result`
//! → 最后的回复 → `turn.ended`。
//!
//! 本机会话要接着聊得下去（施工 MG-24），所以日志不只写给人看：旧版最新的那份摘要写成压缩检查点（[`super::checkpoint`]），开头照新会话
//! 的样子抄（[`Local`]），工具名换成供应商收的（[`super::calls`]），派出去的子代理写成新版的任务。

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::{Value, json};

use super::calls;
use super::checkpoint;
use super::ids;
use super::old::{Session, Turn};
use super::rounds::{self, Round};
use super::said::{Who, said};

/// 旧版运行中那一轮的占位正文：不是她说的。
const PENDING: &str = "<system-reminder>上一轮prompt正在由另一轮回复处理中，你只需要回应用户当前的prompt，不要处理上一轮的prompt</system-reminder>";
/// 旧版给中断的轮末尾加的提示：给模型看的，不是她说的。
const INTERRUPTED: &str = "<system-reminder>上一轮prompt已被中断，除非用户重新要求否则不要处理上一轮的prompt</system-reminder>";

/// 会话头上的几样。
#[derive(Debug, Clone)]
pub struct Head<'a> {
    /// 场所，本机的是 `local`。
    pub venue: &'a str,
    /// 快照的哈希（`sha256:…`）。
    pub policy: &'a str,
    /// 新人格编号。
    pub persona: Option<&'a str>,
    /// 说话的是谁（本机的人、私聊的对方、群）。
    pub who: Who<'a>,
    /// 子会话的父会话（新编号）和深度。
    pub parent: Option<(&'a str, u64)>,
    /// 本机会话的几样，接着聊要的。QQ 的场所会话没有：快照照本机会话借的，权限、记忆的范围都不是群里该有的，一直是只读存档。
    pub local: Option<&'a Local>,
}

/// 本机会话接着聊要的几样（施工 MG-24）。
#[derive(Debug, Clone, Default)]
pub struct Local {
    /// 借快照的那个临时会话第一条 `session.created` 的正文：权限、起不起标题、预设这些照它抄。
    pub opened: Value,
    /// 接着聊时在哪个目录里干活。
    pub cwd: String,
    /// 子会话：默认工作区用哪个会话的（主会话的新编号）。
    pub workspace_from: Option<String>,
    /// 子会话：它在父会话里的任务编号。
    pub job: Option<String>,
    /// 它派出去的子代理会话。
    pub children: Vec<Child>,
}

/// 派出去的一个子代理会话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    /// 旧编号：派它的那次调用照它对。
    pub old: String,
    /// 新编号。
    pub id: String,
    /// 任务编号（`j1`；子会话派的带上它自己的，`j1.1`）。
    pub job: String,
    /// 标题：派它的那次调用没写的用它。
    pub title: String,
}

/// 借来的 `session.created` 里只属于那个临时会话的几格，不抄。`cwd` 是它自己的默认工作区。`model` 是借的那一刻的默认模型，旧版的模型
/// 设置在会话之后才迁，写下来就钉在迁以前的那一个上了：不写，照接着聊的时候的默认模型走。
const TEMPORARY: &[&str] = &[
    "cwd",
    "model",
    "oneshot",
    "origin",
    "parent",
    "depth",
    "workspace_from",
    "forked",
];

/// 子代理的回报的正文：回答旧版已经写在别处，不再抄一遍。
const REPORTED: &str =
    "[旧版派的子代理，已经结束：它的回答在派它的那次调用的结果里，或者在后来叫醒的那一轮里]";

/// 一个附件放进 blob 库以后的样子。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Media {
    /// `sha256:…`。
    pub blob: String,
    /// 文件名。
    pub name: String,
    /// 媒体类型。
    pub media_type: String,
    /// 图片的宽高；不是图片、认不出大小的是 `None`（写成文件块）。
    pub size: Option<(u64, u64)>,
    /// 落成的文件在哪（[`super::kept`]）；没落的是 `None`。
    pub path: Option<String>,
}

/// 工具结果的一样附带。
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// 接在结果的字后面的一块：模型看得到（图、文件、只有路径的附件、没迁过来的那一句）。
    Block(Value),
    /// 给人看的一张图（`tool.result` 的 `sent`）：旧版没给模型看过，新版也不发给它。
    Sent(Value),
}

/// 一个会话里接在别处的块：人说的话后面的附件、工具结果后面的图和文件、提问。都照旧编号。
#[derive(Debug, Clone, Default)]
pub struct Attached {
    /// 人说的话的附件：turn_id → 几个。
    pub user: HashMap<String, Vec<Media>>,
    /// 工具结果的附带：(turn_id, 调用的旧编号) → 几样。
    pub tools: HashMap<(String, String), Vec<Piece>>,
    /// 提问：turn_id → 每一次的 JSON。
    pub questions: HashMap<String, Vec<Value>>,
}

/// 拼好的一个会话。
#[derive(Debug, Clone, Default)]
pub struct Built {
    /// 事件，序号从 1 起。
    pub events: Vec<Value>,
    /// 导了几轮。
    pub turns: u64,
    /// 跳过的摘要行：作废的、空的、场所会话的。
    pub summaries: u64,
    /// 最新的摘要写成的压缩检查点（一个会话最多一个）。
    pub checkpoints: u64,
    /// 附件几个。
    pub attachments: u64,
    /// 没有工具流、只有展示转录的轮（工具细节留给后一步）。
    pub replay_only: u64,
    /// 拼回来的被挤出的轮。
    pub evicted: u64,
    /// 群里拆不出号、写成 `qq:unknown` 的话。
    pub unknown: u64,
    /// 工具结果的附带（图、文件）。
    pub tool_blocks: u64,
    /// 提问。
    pub questions: u64,
    /// 工具的附带对不上调用、没接上的（拼的人数，[`super::import`] 填）。
    pub unplaced: u64,
    /// 没写成的文件、没建成的工作区（导的人数，[`super::import`] 填）。
    pub unwritten: u64,
}

/// 拼事件用的：照先后编序号。
struct Log {
    events: Vec<Value>,
}

impl Log {
    /// 下一条的序号。
    fn next(&self) -> u64 {
        self.events.len() as u64 + 1
    }

    /// 加一条，交回它的序号。
    fn push(
        &mut self,
        (kind, at): (&str, &str),
        turn: Option<u64>,
        by: Value,
        cause: Option<&str>,
        body: Value,
    ) -> u64 {
        let seq = self.next();
        let mut event = json!({"seq": seq, "at": at, "kind": kind, "by": by, "body": body});
        if let Some(turn) = turn {
            event["turn"] = json!(turn);
        }
        if let Some(cause) = cause {
            event["cause"] = json!(cause);
        }
        self.events.push(event);
        seq
    }
}

/// 拼一个会话：`turns` 照先后排好，`attached` 是接在别处的块（照旧编号）。时刻读不懂的照前一条的。
pub fn build(head: &Head<'_>, session: &Session, turns: &[Turn], attached: &Attached) -> Built {
    let mut log = Log { events: Vec::new() };
    let mut built = Built::default();
    let created = ids::parse(&session.created_at).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let mut last = ids::at(created);
    let person = json!({"kind": "person"});
    // 子会话的 `cause` 照新版派它的命令写（`<父会话>/<任务编号>`）：核心照它读回自己是哪个任务，父会话再给它留言，它才报得回去。
    let spawned = head
        .parent
        .zip(head.local.and_then(|local| local.job.as_deref()))
        .map(|((parent, _), job)| format!("{parent}/{job}"));
    log.push(
        ("session.created", &last),
        None,
        person.clone(),
        spawned.as_deref(),
        opening(head),
    );
    let title: String = session.name.trim().chars().take(200).collect();
    if !title.is_empty() {
        log.push(
            ("session.meta_changed", &last),
            None,
            person.clone(),
            None,
            json!({"title": title}),
        );
    }
    // 只看不聊的场所会话照以前的版本一个字不差地写：重跑时核心才认得出它早就导过。
    let resume = head.local.is_some();
    let compacted = resume.then(|| checkpoint::find(turns)).flatten();
    // 只有空白的字当没有：有的供应商不收只有空白的一块，整个请求会被拒。
    let silent = |text: &str| text.is_empty() || (resume && text.trim().is_empty());
    let mut upto = None;
    let mut children = Children::of(head, turns);
    for (n, turn) in turns.iter().enumerate() {
        if let Some(found) = compacted {
            if found.kept == Some(n) {
                upto = Some(log.next() - 1);
            }
            if found.before == n {
                let row = &turns[found.row];
                let at = ids::parse(&row.user_timestamp).map_or_else(|| last.clone(), ids::at);
                // 摘要行的时刻是压缩那一刻；排在它前面的轮说得更晚的，照晚的。写法一样长，照字比就是照时刻比。
                last = last.max(at);
                let upto = upto.unwrap_or(log.next() - 1);
                compact(&mut log, &last, upto, &row.assistant_content);
                built.checkpoints += 1;
            }
        }
        if turn.summary {
            built.summaries += u64::from(compacted.is_none_or(|found| found.row != n));
            continue;
        }
        let said_at = ids::parse(&turn.user_timestamp).map_or_else(|| last.clone(), ids::at);
        last.clone_from(&said_at);
        let cause = format!("legacy-{}", turn.id);
        let cause = (cause.len() <= 128).then_some(cause.as_str());
        let (said_all, attached_now) = said(
            (head.venue, resume),
            head.who,
            turn,
            attached.user.get(&turn.id).map_or(&[][..], Vec::as_slice),
        );
        built.attachments += attached_now;
        built.unknown += said_all.iter().filter(|one| one.unknown).count() as u64;
        built.evicted += u64::from(turn.evicted);
        let mut said_all = said_all.into_iter();
        let Some(first) = said_all.next() else {
            continue;
        };
        let trigger = log.push(
            ("message.user", &said_at),
            None,
            first.by,
            cause,
            first.body,
        );
        // `turn.started` 的 `turn` 是它自己的序号。
        let started = log.next();
        log.push(
            ("turn.started", &said_at),
            Some(started),
            json!({"kind": "kernel"}),
            cause,
            json!({"trigger": trigger}),
        );
        // 同一轮里别的话（群里别人说的、排着并进来的）：带这一轮的编号，排在开轮后面。
        for more in said_all {
            log.push(
                ("message.user", &said_at),
                Some(started),
                more.by,
                None,
                more.body,
            );
        }
        let started_at = said_at.clone();
        let model = json!({
            "kind": "model",
            "endpoint": nonempty(turn.provider.as_deref()),
            "model": nonempty(turn.model.as_deref()),
        });
        let mut rounds: Vec<Round> = rounds::from_flow(turn.tool_flow.as_deref());
        if rounds.is_empty()
            && turn
                .replay_journal
                .as_deref()
                .is_some_and(|j| j.contains("tool_call"))
        {
            rounds = rounds::from_replay(turn.replay_journal.as_deref());
            built.replay_only += 1;
        }
        // 最后一次来回说的、想的：最后的回复和它一样的不再写一遍。提问接在后面，不算。
        let last_said = rounds.last().map(|round| {
            (
                round.assistant_content.clone(),
                round.assistant_reasoning.clone(),
            )
        });
        for exchange in attached.questions.get(&turn.id).into_iter().flatten() {
            rounds.push(rounds::question(exchange));
            built.questions += 1;
        }
        let failed = failures(turn.replay_journal.as_deref());
        let mut seen_names: HashMap<String, usize> = HashMap::new();
        let mut bridged = bridged(attached, &turn.id);
        for round in &rounds {
            let seq = log.next();
            let mut blocks = Vec::new();
            if let Some(reasoning) = round
                .assistant_reasoning
                .as_deref()
                .filter(|r| !r.is_empty())
            {
                blocks.push(json!({"type": "reasoning", "text": reasoning}));
            }
            if !silent(&round.assistant_content) {
                blocks.push(json!({"type": "text", "text": round.assistant_content}));
            }
            let call_ids: Vec<String> = (1..=round.calls.len())
                .map(|k| format!("call_{seq}_{k}"))
                .collect();
            for (call, id) in round.calls.iter().zip(&call_ids) {
                let (name, args) = match resume {
                    true => (calls::name(&call.name), calls::args(&call.arguments)),
                    false => (call.name.clone(), call.arguments.clone()),
                };
                blocks
                    .push(json!({"type": "tool_call", "call_id": id, "name": name, "args": args}));
            }
            if blocks.is_empty() {
                continue;
            }
            log.push(
                ("message.assistant", &started_at),
                Some(started),
                model.clone(),
                None,
                json!({"blocks": blocks, "seen": seq - 1}),
            );
            let mut reported = Vec::new();
            for (call, id) in round.calls.iter().zip(&call_ids) {
                let nth = seen_names.entry(call.name.clone()).or_default();
                // 成没成照展示转录里同名的第几次（工具流里没有这一格；只有转录的轮也照它）。
                let status = if failed
                    .get(&call.name)
                    .is_some_and(|list| list.get(*nth) == Some(&false))
                {
                    "error"
                } else {
                    "ok"
                };
                *nth += 1;
                let at = call
                    .finished_ms
                    .and_then(ids::at_millis)
                    .unwrap_or_else(|| started_at.clone());
                // 核心的驱动给空的结果写一句「没有输出」，给只有空白的不写。
                let output = match silent(&call.output) {
                    true => "",
                    false => call.output.as_str(),
                };
                let mut blocks = vec![json!({"type": "text", "text": output})];
                let mut sent = Vec::new();
                let direct = attached.tools.get(&(turn.id.clone(), call.id.clone()));
                let more = direct.cloned().or_else(|| {
                    bridged
                        .get_mut(&call.name)
                        .and_then(|queue| queue.pop_front())
                });
                for piece in more.into_iter().flatten() {
                    built.tool_blocks += 1;
                    match piece {
                        Piece::Block(block) => blocks.push(block),
                        Piece::Sent(image) => sent.push(image),
                    }
                }
                let mut body = json!({"call_id": id, "status": status, "blocks": blocks});
                if !sent.is_empty() {
                    body["sent"] = json!(sent);
                }
                let started_now = children.take(call);
                if !started_now.is_empty() {
                    body["effects"] = started_now
                        .iter()
                        .map(|child| job_started(child, call))
                        .collect();
                    reported.extend(started_now);
                }
                if let (Some(start), Some(end)) = (call.started_ms, call.finished_ms) {
                    body["duration_ms"] = json!(end.saturating_sub(start));
                }
                log.push(
                    ("tool.result", &at),
                    Some(started),
                    json!({"kind": "tool", "call_id": id}),
                    None,
                    body,
                );
            }
            // 子代理的回报接在这一次来回的结果都齐了以后：夹在两条结果中间，发出去的请求里结果就断开了。
            for child in reported {
                log.push(
                    ("child.reported", &started_at),
                    None,
                    json!({"kind": "session", "id": child.id}),
                    None,
                    json!({"job": child.job, "session": child.id, "reason": "done", "text": REPORTED}),
                );
            }
        }
        let replied = turn
            .assistant_timestamp
            .as_deref()
            .and_then(ids::parse)
            .map_or_else(|| started_at.clone(), ids::at);
        let content = reply(&turn.assistant_content);
        let (last_text, last_thought) = match &last_said {
            Some((text, thought)) => (Some(text.as_str()), thought.as_deref()),
            None => (None, None),
        };
        let mut blocks = Vec::new();
        if let Some(reasoning) = turn
            .assistant_reasoning
            .as_deref()
            .filter(|r| !r.is_empty())
            && last_thought != Some(reasoning)
        {
            blocks.push(json!({"type": "reasoning", "text": reasoning}));
        }
        if !silent(content) && last_text != Some(content) {
            blocks.push(json!({"type": "text", "text": content}));
        }
        if !blocks.is_empty() {
            let seq = log.next();
            log.push(
                ("message.assistant", &replied),
                Some(started),
                model.clone(),
                None,
                json!({"blocks": blocks, "seen": seq - 1}),
            );
        }
        let reason = if turn.status == "completed" {
            "completed"
        } else {
            "interrupted"
        };
        log.push(
            ("turn.ended", &replied),
            Some(started),
            json!({"kind": "kernel"}),
            None,
            json!({"reason": reason}),
        );
        last = replied;
        built.turns += 1;
    }
    built.events = log.events;
    built
}

/// `session.created` 的正文。本机会话照借来的那一份抄（权限、起不起标题、预设……，和你现在新开一个会话一样），换掉只属于临时会话的
/// 几格；QQ 的场所会话写死。
fn opening(head: &Head<'_>) -> Value {
    let mut body = match head.local {
        Some(local) => {
            let mut body = local.opened.clone();
            if let Some(cells) = body.as_object_mut() {
                for cell in TEMPORARY {
                    cells.remove(*cell);
                }
            }
            body["cwd"] = json!(local.cwd);
            if let Some(from) = &local.workspace_from {
                body["workspace_from"] = json!(from);
            }
            body
        }
        None => json!({
            "permission": {"level": "full", "read_only": false},
            "titles": false,
        }),
    };
    body["venue"] = json!(head.venue);
    body["policy"] = json!(head.policy);
    if let Some(persona) = head.persona {
        body["persona"] = json!(persona);
    }
    if matches!(head.who, Who::Group(_)) {
        body["confined"] = json!(true);
    }
    if let Some((parent, depth)) = head.parent {
        body["parent"] = json!(parent);
        body["depth"] = json!(depth);
    }
    body
}

/// 摘要写成压缩检查点：照新版手动压缩的样子单开一轮（没有 `trigger` 的 `turn.started`，不进上下文），替代到第 `upto` 条。
fn compact(log: &mut Log, at: &str, upto: u64, summary: &str) {
    let started = log.next();
    let kernel = json!({"kind": "kernel"});
    for (kind, body) in [
        ("turn.started", json!({})),
        (
            "context.compacted",
            json!({"upto": upto, "summary": summary.trim()}),
        ),
        ("turn.ended", json!({"reason": "completed"})),
    ] {
        log.push((kind, at), Some(started), kernel.clone(), None, body);
    }
}

/// 还没写成任务的子代理会话。新版载入父会话时，日志里有没派成的 `subagent` 调用的，会把父会话没记下 `job.started` 的子会话当成派到一半的
/// 收进回收处（核心的 `sessions/orphans.rs`），所以每一个都要记在派它的那次调用上，跟一份回报：不等、也不会再叫醒父会话。
struct Children<'a> {
    waiting: Vec<&'a Child>,
    /// 哪一次调用派的已经不知道了的（那一轮被挤出去了，只剩字）：记在头一次调用上。
    unlinked: Vec<&'a Child>,
}

impl<'a> Children<'a> {
    fn of(head: &Head<'a>, turns: &[Turn]) -> Children<'a> {
        let all = head.local.map_or(&[][..], |local| &local.children);
        if all.is_empty() {
            return Children {
                waiting: Vec::new(),
                unlinked: Vec::new(),
            };
        }
        let linked: HashSet<String> = turns
            .iter()
            .flat_map(|turn| rounds::from_flow(turn.tool_flow.as_deref()))
            .flat_map(|round| round.calls)
            .filter_map(|call| call.child_session_id)
            .collect();
        let (waiting, unlinked) = all.iter().partition(|child| linked.contains(&child.old));
        Children { waiting, unlinked }
    }

    /// 这一次调用派的（和哪一次派的不知道了的）。
    fn take(&mut self, call: &rounds::Call) -> Vec<&'a Child> {
        let mut taken = std::mem::take(&mut self.unlinked);
        if let Some(old) = call.child_session_id.as_deref()
            && let Some(at) = self.waiting.iter().position(|child| child.old == old)
        {
            taken.push(self.waiting.remove(at));
        }
        taken
    }
}

/// 派子代理的效果：标题照那次调用写的。
fn job_started(child: &Child, call: &rounds::Call) -> Value {
    let title = (call.child_session_id.as_deref() == Some(child.old.as_str()))
        .then(|| calls::description(&call.arguments))
        .flatten()
        .unwrap_or_else(|| child.title.clone());
    json!({"kind": "job.started", "job": child.job, "what": "agent", "title": title, "session": child.id})
}

/// 旧版接入 QQ 的工具（表情包这些）出的图，`tool_id` 是 `bridge_<工具名>_<这一次调用里第几张>`，对不上调用的编号：照工具名排成
/// 队，一张一份，这一轮里同名的调用照先后一次领一份。一次调用出了好几张的（第 2 张起）拼不回是哪一次的，照先后接着领；主人那份
/// 15 张都是第 1 张。
fn bridged(attached: &Attached, turn: &str) -> HashMap<String, VecDeque<Vec<Piece>>> {
    let mut found: Vec<(&str, &str, &Vec<Piece>)> = attached
        .tools
        .iter()
        .filter(|((owner, _), _)| owner == turn)
        .filter_map(|((_, call), blocks)| {
            let rest = call.strip_prefix("bridge_")?;
            let (name, nth) = rest.rsplit_once('_')?;
            nth.bytes()
                .all(|b| b.is_ascii_digit())
                .then_some((name, nth, blocks))
        })
        .collect();
    found.sort_by(|left, right| (left.0, left.1).cmp(&(right.0, right.1)));
    let mut queues: HashMap<String, VecDeque<Vec<Piece>>> = HashMap::new();
    for (name, _, blocks) in found {
        // 同一个编号下的几张（每次调用都是第 1 张）照出的先后。
        let queue = queues.entry(name.to_string()).or_default();
        queue.extend(blocks.iter().map(|block| vec![block.clone()]));
    }
    queues
}

/// 最后的回复：运行中的占位当没有，中断时加的提示去掉。
fn reply(content: &str) -> &str {
    if content == PENDING {
        return "";
    }
    content
        .strip_suffix(INTERRUPTED)
        .map_or(content, str::trim_end)
}

/// 供应商、模型：空的写 `legacy`。
fn nonempty(text: Option<&str>) -> &str {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or("legacy")
}

/// 展示转录里每个工具名依次成没成（`tool_result` 的 `ok`）。读不懂的是空的。
fn failures(journal: Option<&str>) -> HashMap<String, Vec<bool>> {
    let mut found: HashMap<String, Vec<bool>> = HashMap::new();
    let entries: Vec<Value> = journal
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    for entry in entries {
        if entry["kind"] == "tool_result"
            && let Some(name) = entry["name"].as_str()
        {
            found
                .entry(name.to_string())
                .or_default()
                .push(entry["ok"].as_bool().unwrap_or(true));
        }
    }
    found
}
