//! 人格（细则第六节、第十一节已定第 2 条）：旧人格映射成新人格，会话、记忆都照这张表写新编号。
//!
//! - 旧 `default`（旧版的 Miyu，提示词编进二进制、从不落盘）新建成名字叫 Miyu 的人格，提示词取迁移包带的旧版原文
//!   （`legacy/`，旧版仓库 `5df19e2f` 的 `src/prompts/`），人改过的（`hints/default.md`、`dialogs/default.md`）盖在上面；
//! - 旧 `dev`（开发模式）映射成无人格：不建人格，它的会话导成不带人格的，记忆导进无人格那一间（[`NO_PERSONA`]）；
//! - `data/prompts/<名字>.md`（`system-prompt.md` 除外）每一个新建一个；
//! - 新版已经有同名人格的不建、映射到它、不改它：重跑也就是这样，不重复建。

mod dialogs;
mod read;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::core::{Core, Said};
use crate::words::Language;
use crate::words::personas::Personas;

pub use dialogs::parse as parse_dialogs;
pub use read::{Extra, Found, read, scope_name};

/// 核心里无人格那一间记忆的编号（核心 `miyu_store::recall::NO_PERSONA`）：`memory.*` 的 `persona` 写它指无人格那一间。
pub const NO_PERSONA: &str = "_none";

/// 旧版 Miyu 的人设、角色扮演提示、示范对话（旧版仓库 `src/prompts/` 原样）。
pub const LEGACY_PERSONA: &str = include_str!("../legacy/miyu.md");
/// 同上，角色扮演提示。
pub const LEGACY_HINT: &str = include_str!("../legacy/miyu.hint.md");
/// 同上，示范对话。
pub const LEGACY_DIALOGS: &str = include_str!("../legacy/miyu-dialogs.md");

/// 一个旧人格：要建成什么样。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Old {
    /// 旧 scope：会话库、记忆目录里写的那个。
    pub scope: String,
    /// 新人格的名字（同名的已经有了就映射到它）。
    pub name: String,
    /// 哪一种。
    pub kind: Kind,
    /// 人设。
    pub persona: Option<String>,
    /// 角色扮演提示（旧版的手写提醒）。空的不写。
    pub reminders: Option<String>,
    /// 示范对话，一对一对。
    pub examples: Vec<(String, String)>,
    /// 头像在副本里的位置。
    pub avatar: Option<std::path::PathBuf>,
}

/// 旧人格的哪一种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 旧版的 Miyu（`default`）。
    Miyu,
    /// 开发模式（`dev`）：映射成无人格。
    Dev,
    /// `data/prompts/<名字>.md`。
    Prompt,
}

/// 映射表的一行（写进给 agent 的报告）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mapped {
    /// 旧 scope。
    pub old: String,
    /// 名字。
    pub name: String,
    /// 新编号；无人格的、没映射上的是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<String>,
    /// 怎么来的。
    pub how: How,
    /// 没建成、头像没传上这样的一句。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// 映射是怎么来的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// 这一次新建的。
    Created,
    /// 新版已经有同名的。
    Existing,
    /// 无人格（旧 `dev`）：会话不带人格，记忆进无人格那一间。
    NoPersona,
    /// 没映射上（建的时候核心拒了）。
    Missing,
}

/// 会话、记忆落在哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// 这个新人格。
    Persona(&'a str),
    /// 无人格。
    NoPersona,
}

impl Mapped {
    /// 这个旧人格的会话、记忆落在哪；没映射上的是 `None`。
    #[must_use]
    pub fn target(&self) -> Option<Target<'_>> {
        match (self.how, self.new.as_deref()) {
            (How::NoPersona, _) => Some(Target::NoPersona),
            (_, Some(id)) => Some(Target::Persona(id)),
            (_, None) => None,
        }
    }
}

/// 照 `olds` 建、映射，交回映射表（顺序同 `olds`）。一个建不成的不挡别的，写进那一行的 `note`。
///
/// # Errors
///
/// 列不出新版的人格（`persona.list` 被拒、连接断了）：[`Said`]。
/// `note` 照 `language` 写（[`crate::words::personas`]）。
pub fn apply(core: &mut dyn Core, olds: &[Old], language: Language) -> Result<Vec<Mapped>, Said> {
    let words = crate::words::personas::words(language);
    let listed = core.call("persona.list", json!({}))?;
    let existing: Vec<(String, Option<String>)> = listed["personas"]
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|one| {
                    let id = one["persona"].as_str()?.to_string();
                    Some((id, one["name"].as_str().map(str::to_string)))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut mapped = Vec::with_capacity(olds.len());
    for old in olds {
        mapped.push(one(core, old, &existing, words));
    }
    Ok(mapped)
}

/// 一个旧人格：映射到已有的，或者新建。
fn one(
    core: &mut dyn Core,
    old: &Old,
    existing: &[(String, Option<String>)],
    words: &Personas,
) -> Mapped {
    let row = |new: Option<String>, how: How, note: Option<String>| Mapped {
        old: old.scope.clone(),
        name: old.name.clone(),
        new,
        how,
        note,
    };
    if old.kind == Kind::Dev {
        return row(None, How::NoPersona, None);
    }
    if let Some((id, _)) = existing
        .iter()
        .find(|(_, name)| name.as_deref() == Some(old.name.as_str()))
    {
        return row(Some(id.clone()), How::Existing, None);
    }
    let created = match core.call("persona.set", create_params(old)) {
        Ok(created) => created,
        Err(said) => return row(None, How::Missing, Some(said.to_string())),
    };
    let Some(id) = created["persona"].as_str().map(str::to_string) else {
        return row(None, How::Missing, Some(words.no_id.to_string()));
    };
    let note = old
        .avatar
        .as_ref()
        .and_then(|avatar| set_avatar(core, &id, avatar).err())
        .map(|said| (words.avatar_failed)(&said.to_string()));
    row(Some(id), How::Created, note)
}

/// 新建的参数：名字，有的提示词。
fn create_params(old: &Old) -> Value {
    let mut prompts = Map::new();
    if let Some(text) = old.persona.as_deref().filter(|text| !text.is_empty()) {
        prompts.insert("persona".to_string(), json!({"text": text}));
    }
    if let Some(text) = old.reminders.as_deref().filter(|text| !text.is_empty()) {
        prompts.insert("reminders".to_string(), json!({"text": text}));
    }
    if !old.examples.is_empty() {
        let pairs: Vec<Value> = old
            .examples
            .iter()
            .map(|(user, assistant)| json!({"user": user, "assistant": assistant}))
            .collect();
        prompts.insert("examples".to_string(), json!({"pairs": pairs}));
    }
    let mut params = json!({"changes": [{"key": "persona.name", "value": old.name}]});
    if !prompts.is_empty() {
        params["prompts"] = Value::Object(prompts);
    }
    params
}

/// 传头像：先放进 blob 库，再写给人格。
fn set_avatar(core: &mut dyn Core, persona: &str, path: &std::path::Path) -> Result<(), Said> {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let put = core.call("blob.put", json!({"path": absolute.display().to_string()}))?;
    let blob = put["blob"].clone();
    core.call(
        "persona.set",
        json!({"persona": persona, "avatar": {"blob": blob}}),
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests;
