//! 记忆（细则第三节、记忆类别对照）：每个旧人格的 `memory.db` 里的知识点 `facts` 判成新版的一条，经 `memory.import` 导进映射到
//! 的那个新人格（映射成无人格的进无人格那一间，一批不超过 500 条），再 `memory.dream` 合掉和新版已经记下的重复。`origin` 是 `miyu-legacy:<旧人格>:facts:<id>`：
//! 重跑照它跳过，删掉的也不再导回来。
//!
//! 不导的：`self`、不是 `active` 的、超过 120 字的（不拆、不调模型：给 agent 读的那份报告里写在压缩包的哪个库哪一行，以后改短了再
//! 照同一个 `origin` 导）。日记 `episodes`、改动记录、向量这些只在压缩包里。

mod read;

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::{Core, Said};
use crate::layout::Layout;
use crate::personas::{Mapped, NO_PERSONA, Target};
use crate::report::{Item, Pending, Skip, Status};
use crate::words::Language;
use crate::words::memories::Memories;

pub use read::{Fact, Judged, Raw, judge, read};

/// 一批最多几条（`memory.import` 的上限）。
const BATCH: usize = 500;
/// 整理忙着的，隔多久再问。
const BUSY_WAIT: Duration = Duration::from_secs(10);
/// 最多问几次（五分钟）。
const BUSY_TRIES: u32 = 30;

/// 迁记忆：读 `copy` 的每个旧人格的库，人格照 `mapped`，导进 `core`。`pause` 是等整理时睡的（测试换成不睡的）。交回报告的一项、
/// 留给以后接着迁的（超长的）。
///
/// # Errors
///
/// 连接断了。
pub fn migrate(
    core: &mut dyn Core,
    copy: &Layout,
    mapped: &[Mapped],
    pause: fn(Duration),
    language: Language,
) -> Result<(Item, Vec<Pending>), Said> {
    let words = crate::words::memories::words(language);
    let dir = copy.personas();
    let source = dir
        .strip_prefix(&copy.root)
        .unwrap_or(&dir)
        .to_string_lossy()
        .replace('\\', "/");
    let mut item = Item {
        what: "memories".to_string(),
        status: Status::Migrated,
        source: (words.source)(&source),
        format: words.format.to_string(),
        migrated: 0,
        skipped: Vec::new(),
        target: Some("memory.import".to_string()),
        note: None,
    };
    let mut pending = Vec::new();
    let mut notes = Vec::new();
    let mut scopes: Vec<String> = fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().join("memory").join("memory.db").is_file())
                .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    scopes.sort();
    // 没有记忆库的不问核心。
    let owners = if scopes.is_empty() {
        HashSet::new()
    } else {
        owners(core, copy)
    };
    for scope in &scopes {
        let db = dir.join(scope).join("memory").join("memory.db");
        let at = format!("{source}/{scope}/memory/memory.db");
        let facts = match read(&db, scope, &owners) {
            Ok(facts) => facts,
            Err(error) => {
                notes.push((words.unreadable)(scope, &error.to_string()));
                item.status = Status::Partial;
                continue;
            }
        };
        if facts.is_empty() {
            continue;
        }
        let Some(target) = mapped
            .iter()
            .find(|row| row.old == *scope)
            .and_then(Mapped::target)
        else {
            notes.push((words.unmapped)(scope, facts.len()));
            item.skipped
                .extend(facts.iter().map(|fact| skip(&fact.origin, "unmapped")));
            continue;
        };
        let persona = match target {
            Target::Persona(id) => id,
            Target::NoPersona => NO_PERSONA,
        };
        let outcome = one(core, persona, &facts, (pause, words))?;
        for fact in &facts {
            if let Judged::Skip(why, kind) = &fact.judged {
                item.skipped.push(skip(&fact.origin, why));
                if *why == "too-long" {
                    pending.push(Pending {
                        what: "memory-too-long".to_string(),
                        source: at.clone(),
                        table: Some("facts".to_string()),
                        key: fact.id.to_string(),
                        note: Some(format!("origin {}，原来的类 {kind}", fact.origin)),
                    });
                }
            }
        }
        item.migrated += outcome.imported;
        item.skipped
            .extend(outcome.refused.iter().map(|origin| skip(origin, "refused")));
        notes.push(outcome.note(scope, target, &facts, words));
        if outcome.stopped {
            item.status = Status::Partial;
        }
    }
    if scopes.is_empty() {
        item.status = Status::Skipped;
        notes.push(words.none.to_string());
    }
    if owners.is_empty() && !scopes.is_empty() {
        notes.push(words.no_owner.to_string());
    }
    if item.status == Status::Migrated && item.skipped.iter().any(|skip| skip.why != "duplicate") {
        item.status = Status::Partial;
    }
    item.note = Some(language.sentences(&notes));
    Ok((item, pending))
}

/// 一个人格导完的样子。
#[derive(Debug, Default)]
struct Outcome {
    imported: u64,
    duplicate: u64,
    /// 核心整批拒了的（`bad_params` 之类）那一批的 origin。
    refused: Vec<String>,
    /// 整理的回执，或者为什么没整理。
    dream: String,
    /// 记忆软件包没装、整批被拒：没导完。
    stopped: bool,
}

impl Outcome {
    /// 给人看的一句（只有条数）。
    fn note(&self, scope: &str, target: Target, facts: &[Fact], words: &Memories) -> String {
        let mut guessed: std::collections::BTreeMap<String, u64> =
            std::collections::BTreeMap::new();
        let mut by_name = 0;
        let mut skipped: std::collections::BTreeMap<&str, u64> = std::collections::BTreeMap::new();
        for fact in facts {
            match &fact.judged {
                Judged::Import {
                    guessed: Some((suggested, class)),
                    ..
                } => *guessed.entry(format!("{suggested}→{class}")).or_default() += 1,
                Judged::Import { by_name: true, .. } => by_name += 1,
                Judged::Skip(why, _) => *skipped.entry(why).or_default() += 1,
                Judged::Import { .. } => {}
            }
        }
        let persona = match target {
            Target::Persona(id) => Some(id),
            Target::NoPersona => None,
        };
        let mut note = (words.imported)(scope, persona, self.imported, self.duplicate);
        if !skipped.is_empty() {
            note.push_str(&(words.not_imported)(&format!("{skipped:?}")));
        }
        if !guessed.is_empty() {
            note.push_str(&(words.guessed)(&format!("{guessed:?}")));
        }
        if by_name > 0 {
            note.push_str(&(words.by_name)(by_name));
        }
        note.push_str(&(words.dream)(&self.dream));
        note
    }
}

/// 一个人格：照批导，再整理。
fn one(
    core: &mut dyn Core,
    persona: &str,
    facts: &[Fact],
    (pause, words): (fn(Duration), &Memories),
) -> Result<Outcome, Said> {
    let items: Vec<(&str, &Value)> = facts
        .iter()
        .filter_map(|fact| match &fact.judged {
            Judged::Import { item, .. } => Some((fact.origin.as_str(), item)),
            Judged::Skip(..) => None,
        })
        .collect();
    let mut outcome = Outcome::default();
    for batch in items.chunks(BATCH) {
        let sent: Vec<&Value> = batch.iter().map(|(_, item)| *item).collect();
        match core.call("memory.import", json!({"persona": persona, "items": sent})) {
            Ok(answer) => {
                outcome.imported += answer["imported"].as_u64().unwrap_or_default();
                outcome.duplicate += answer["skipped"].as_u64().unwrap_or_default();
            }
            Err(said) if fatal(&said) => return Err(said),
            Err(said) => {
                outcome
                    .refused
                    .extend(batch.iter().map(|(origin, _)| (*origin).to_string()));
                outcome.stopped = true;
                outcome.dream = (words.refused)(&said.code);
                return Ok(outcome);
            }
        }
    }
    outcome.dream = dream(core, persona, pause, words)?;
    Ok(outcome)
}

/// 整理一次：忙着的隔十秒再问，最多五分钟；等不到的不算失败。交回给人看的回执。
fn dream(
    core: &mut dyn Core,
    persona: &str,
    pause: fn(Duration),
    words: &Memories,
) -> Result<String, Said> {
    for _ in 0..BUSY_TRIES {
        match core.call("memory.dream", json!({"persona": persona})) {
            Ok(answer) => {
                return Ok((words.dreamed)(
                    answer["given"].as_u64().unwrap_or_default(),
                    answer["retired"].as_u64().unwrap_or_default(),
                    answer["revised"].as_u64().unwrap_or_default(),
                ));
            }
            Err(said) if said.code == "memory_busy" => pause(BUSY_WAIT),
            Err(said) if fatal(&said) => return Err(said),
            Err(said) => {
                return Ok((words.dream_failed)(&said.code));
            }
        }
    }
    Ok(words.dream_busy.to_string())
}

/// 连接断了、没回：整个迁移停下。
fn fatal(said: &Said) -> bool {
    matches!(
        said.code.as_str(),
        "io" | "disconnected" | "no_answer" | "unreachable"
    )
}

fn skip(key: &str, why: &str) -> Skip {
    Skip {
        key: key.to_string(),
        why: why.to_string(),
    }
}

/// 主人的号（`qq:<号>`）：新版系统配置 `[external.bindings]` 里写了的；没有的看旧配置 `platforms.qq.admin_users`。
fn owners(core: &mut dyn Core, copy: &Layout) -> HashSet<String> {
    let mut found = HashSet::new();
    if let Ok(answer) = core.call("config.get", json!({})) {
        for (key, entry) in answer["items"].as_object().into_iter().flatten() {
            if key == "external.bindings" {
                for (who, value) in entry["value"].as_object().into_iter().flatten() {
                    if value.as_str().is_some_and(|value| !value.is_empty()) {
                        found.insert(who.clone());
                    }
                }
            } else if let Some(who) = key.strip_prefix("external.bindings.")
                && entry["value"]
                    .as_str()
                    .is_some_and(|value| !value.is_empty())
            {
                found.insert(who.to_string());
            }
        }
    }
    if found.is_empty() {
        found.extend(old_admins(&copy.config()));
    }
    found
}

/// 旧配置（JSONC）里 `platforms.qq.admin_users` 的号。读不了、没写的是空的。
fn old_admins(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Some(config) = crate::jsonc::parse(&text) else {
        return Vec::new();
    };
    config["platforms"]["qq"]["admin_users"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|one| match one {
            Value::String(qq) => Some(qq.clone()),
            Value::Number(qq) => Some(qq.to_string()),
            _ => None,
        })
        .filter(|qq| !qq.is_empty())
        .map(|qq| format!("qq:{qq}"))
        .collect()
}

#[cfg(test)]
mod tests;
