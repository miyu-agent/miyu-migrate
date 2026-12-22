//! 会话（`sessions`）、QQ 消息记录（`qq-records`）的字：旧格式一句话、迁完那一句。英文里接在上一句后面的，开头带一个空格。

use std::path::Path;

use super::Language;

/// 会话的字。
pub struct Sessions {
    /// 旧格式一句话。
    pub format: &'static str,
    /// 旧根里没有会话库。
    pub none: &'static str,
    /// 会话库比认得的新：它的版本、认得的版本。
    pub too_new: fn(i64, i64) -> String,
    /// 会话库读不了。
    pub unreadable: fn(&str) -> String,
    /// 暂存目录建不了。
    pub no_stage: fn(&str) -> String,
    /// 被挤出上下文的库几个读不了、哪几个。
    pub evicted_unreadable: fn(usize, &str) -> String,
    /// 几轮、几个附件。
    pub turns: fn(u64, u64) -> String,
    /// 几个会话的最新一份摘要写成了压缩检查点。
    pub checkpoints: fn(u64) -> String,
    /// 几条摘要行没导：作废的、空的、QQ 会话的。
    pub summaries: fn(u64) -> String,
    /// 本机会话几个：能接着聊。
    pub ready: fn(u64) -> String,
    /// 以前迁成只能看的几个，这一次转成了能接着聊的。
    pub converted: fn(u64) -> String,
    /// 以前迁的、日志里没有工作目录的里面，几个没换到以前的工作目录，核心的代码。
    pub unmoved: fn(u64, &str) -> String,
    /// 核心太旧，几个还只能看。
    pub too_old: fn(u64) -> String,
    /// 核心没转成，几个还只能看，核心的代码。
    pub stuck: fn(u64, &str) -> String,
    /// QQ 的会话几个：只能看。
    pub venues: fn(u64) -> String,
    /// 在新版里删掉过、没有恢复的几个。
    pub deleted: fn(u64) -> String,
    /// 子代理会话几个：和主会话一起，头一次导。
    pub children: fn(u64) -> String,
    /// 子代理会话几个：以前就迁移过、还在。
    pub children_before: fn(u64) -> String,
    /// 从回收处恢复的子代理会话几个。
    pub restored: fn(u64) -> String,
    /// 重新导入的子代理会话几个。
    pub reimported: fn(u64) -> String,
    /// 没有补回来的子代理会话几个，核心的代码。
    pub lost: fn(u64, &str) -> String,
    /// 以前导过的几个。
    pub present: fn(u64) -> String,
    /// 人格没映射上的几个。
    pub unmapped: fn(u64) -> String,
    /// 只有展示转录的几轮。
    pub replay_only: fn(u64) -> String,
    /// 拼回去的被挤出的几轮。
    pub evicted: fn(u64) -> String,
    /// 群里拆不出是谁说的几条。
    pub unknown: fn(u64) -> String,
    /// 工具结果后面接的图、文件几样。
    pub tool_blocks: fn(u64) -> String,
    /// 对不上调用的图、文件几样。
    pub unplaced: fn(u64) -> String,
    /// 没写进会话目录的文件几个。
    pub unwritten: fn(u64) -> String,
    /// 提问几次。
    pub questions: fn(u64) -> String,
}

/// QQ 消息记录的字。
pub struct Records {
    /// 旧格式一句话。
    pub format: &'static str,
    /// 旧根里没有。
    pub none: &'static str,
    /// 不是认得的那一版。
    pub wrong_version: fn(i64) -> String,
    /// 读不了。
    pub unreadable: fn(&str) -> String,
    /// 写不了转出来的文件。
    pub cannot_write: fn(&Path, &str) -> String,
    /// 转出几条消息、几件撤回，写在哪。
    pub converted: fn(u64, u64, &Path) -> String,
    /// 几条不是 QQ 的。
    pub foreign: fn(u64) -> String,
    /// im 新收了几条消息、几件群事件。
    pub added: fn(u64, u64) -> String,
    /// im 里本来就有的几条、编号被占的几条。
    pub same: fn(u64, u64) -> String,
    /// 收尾的句号。
    pub full_stop: &'static str,
    /// im 没导：它的头一行、改好以后跑的命令。
    pub refused: fn(&str, &str) -> String,
    /// 跑不了 im：系统的原话、装上以后跑的命令。
    pub cannot_run: fn(&str, &str) -> String,
}

static SESSIONS_ZH: Sessions = Sessions {
    format: "SQLite（user_version 1-40）：sessions 一行一个会话（kind user/ask/voice/subagent，owner 非空是成员的），turns 一行一轮（user_content/display_content、assistant_content/assistant_reasoning、tool_flow JSON、replay_journal JSON、is_summary 摘要行），user_attachments 附件（data 列或 state/attachments/<编号>/<文件名>），platform_session_bindings 绑场所",
    none: "旧根里没有会话库。",
    too_new: |version, newest| {
        format!("会话库的版本 {version} 比认得的 {newest} 新，整库留在压缩包里。")
    },
    unreadable: |error| format!("会话库读不了：{error}"),
    no_stage: |error| format!("暂存目录建不了：{error}"),
    evicted_unreadable: |n, scopes| {
        format!("被挤出上下文的库有 {n} 个读不了（{scopes}），留在压缩包里。")
    },
    turns: |turns, attachments| format!("{turns} 轮，{attachments} 个附件。"),
    checkpoints: |n| {
        format!(
            "{n} 个会话在旧版里压缩过：最新的那份摘要写成了新版的压缩检查点，摘要之前的轮照样可以翻看、搜索，但是不会再发给模型。"
        )
    },
    summaries: |n| format!("另有 {n} 条摘要行没有导入：已经作废的，或者属于 QQ 的会话。"),
    ready: |n| format!("本机会话 {n} 个可以接着聊：打开会话，直接发送消息即可。"),
    converted: |n| {
        format!("以前迁移的会话里，有 {n} 个当时只能查看，这一次转换成了可以接着聊的会话。")
    },
    unmoved: |n, codes| {
        format!(
            "有 {n} 个会话（包括子代理会话）没有换到以前使用的工作目录（{codes}）：如果会话没有记录过工作目录，接着聊时 AI 会在你的家目录里工作。你可以在会话里输入 `/workspace <路径>` 更换。"
        )
    },
    too_old: |n| {
        format!(
            "本机会话 {n} 个目前只能查看和搜索，还不能接着聊：你的 Miyu 版本太旧，没有转换会话的功能。请升级 Miyu，然后重新运行一次迁移，这些会话就可以接着聊，内容不会重复导入。"
        )
    },
    stuck: |n, codes| {
        format!(
            "本机会话 {n} 个没有转换成功（{codes}），目前是只读存档。重新运行一次迁移会再次转换，内容不会重复导入。"
        )
    },
    deleted: |n| format!("有 {n} 个会话以前迁移过，后来你在新版里删除了，这一次没有恢复。"),
    venues: |n| {
        format!(
            "QQ 的会话 {n} 个是只读存档，不能接着聊：迁移时借用的是本机会话的权限和记忆范围，不适合放到群聊和私聊里用；你在 QQ 里继续聊时，用的是新版自己的会话。"
        )
    },
    children: |n| format!("子代理会话 {n} 个作子会话，和主会话一起导。"),
    children_before: |n| format!("子代理会话 {n} 个以前就作为子会话迁移过，这一次没有重复导入。"),
    restored: |n| {
        format!(
            "有 {n} 个子代理会话以前被旧版本的 Miyu 误移进回收处，这一次恢复了；如果其中有你自己删除的，你可以再删除一次。"
        )
    },
    reimported: |n| {
        format!(
            "有 {n} 个子代理会话已经不在新版里，这一次从旧版的数据重新导入了：旧版本的 Miyu 会把子代理会话误移进回收处，7 天以后删除。"
        )
    },
    lost: |n, codes| {
        format!(
            "有 {n} 个子代理会话不在新版里，这一次没有恢复成功（{codes}）。回收处里的会话只保留 7 天，请尽快把 Miyu 升级到最新版本，然后重新运行一次迁移。"
        )
    },
    present: |n| format!("其中 {n} 个会话以前就迁移过，这一次没有重复导入，内容保持原样。"),
    unmapped: |n| format!("{n} 个会话的人格没映射上，导成了不使用人格的会话。"),
    replay_only: |n| format!("{n} 轮只有展示转录：工具照转录拼的，参数和输出被旧版截过。"),
    evicted: |n| format!("被挤出上下文的 {n} 轮拼回了原来的会话。"),
    unknown: |n| format!("群里 {n} 条话拆不出是谁说的，记成 qq:unknown。"),
    tool_blocks: |n| format!("工具结果后面接了 {n} 张图、文件。"),
    unplaced: |n| {
        format!(
            "工具出的图、文件有 {n} 样对不上调用（那一轮的工具细节没有了，例如被挤出的轮），没接上，留在压缩包里。"
        )
    },
    unwritten: |n| {
        format!("有 {n} 个附件、工具输出的文件或者工作目录没有写进新版的数据根，原件在压缩包里。")
    },
    questions: |n| format!("提问 {n} 次写成了 ask_user。"),
};

static SESSIONS_EN: Sessions = Sessions {
    format: "SQLite (user_version 1-40): sessions, one row per session (kind user/ask/voice/subagent, a non-empty owner means a member's), turns, one row per turn (user_content/display_content, assistant_content/assistant_reasoning, tool_flow JSON, replay_journal JSON, is_summary for summary rows), user_attachments for attachments (the data column or state/attachments/<id>/<file name>), platform_session_bindings for venue bindings",
    none: "No session database in the old root.",
    too_new: |version, newest| {
        format!(
            "The session database is version {version}, newer than the {newest} this program knows; the whole database stays in the archive."
        )
    },
    unreadable: |error| format!("Cannot read the session database: {error}"),
    no_stage: |error| format!("Cannot create the staging folder: {error}"),
    evicted_unreadable: |n, scopes| {
        format!(
            "{n} database(s) of turns pushed out of context could not be read ({scopes}); they stay in the archive."
        )
    },
    turns: |turns, attachments| format!("{turns} turn(s), {attachments} attachment(s)."),
    checkpoints: |n| {
        format!(
            "{n} session(s) had been compacted by the old version: the latest summary became a compaction checkpoint, and the turns before it can still be read and searched but are no longer sent to the model."
        )
    },
    summaries: |n| {
        format!(
            "{n} other summary row(s) were not imported: superseded ones, or ones from QQ sessions."
        )
    },
    ready: |n| {
        format!("{n} local session(s) can be continued: open the session and send a message.")
    },
    converted: |n| {
        format!(
            "{n} session(s) migrated earlier could only be viewed at that time; this run converted them so that you can continue them."
        )
    },
    unmoved: |n, codes| {
        format!(
            "{n} session(s), subagent sessions included, could not be moved to the working directory used before ({codes}): if a session has no recorded working directory, the AI works in your home folder when you continue. Enter `/workspace <path>` in the session to change it."
        )
    },
    too_old: |n| {
        format!(
            "{n} local session(s) can only be viewed and searched for now: your Miyu is too old to convert them into sessions you can continue. Upgrade Miyu and run the migration again; you can then continue them, and nothing is imported twice."
        )
    },
    stuck: |n, codes| {
        format!(
            "{n} local session(s) could not be converted ({codes}) and are read-only archives for now. Running the migration again tries once more, and nothing is imported twice."
        )
    },
    deleted: |n| {
        format!(
            "{n} session(s) migrated earlier were deleted by you in the new version and were not restored."
        )
    },
    venues: |n| {
        format!(
            "{n} QQ session(s) are read-only archives and cannot be continued: they were imported with the permissions and memory scope of a local session, which do not suit group and private chats. When you go on chatting in QQ, the new version uses its own sessions."
        )
    },
    children: |n| {
        format!(
            "{n} subagent session(s) imported as child sessions together with their main session."
        )
    },
    children_before: |n| {
        format!(
            "{n} subagent session(s) had been migrated before as child sessions and were not imported again."
        )
    },
    restored: |n| {
        format!(
            "{n} subagent session(s) had been moved to the trash by mistake by an older version of Miyu, and this run restored them. If you deleted any of them yourself, you can delete them again."
        )
    },
    reimported: |n| {
        format!(
            "{n} subagent session(s) were no longer in the new version, and this run imported them again from the old data: older versions of Miyu move subagent sessions to the trash by mistake and delete them after 7 days."
        )
    },
    lost: |n, codes| {
        format!(
            "{n} subagent session(s) are missing from the new version and could not be restored this time ({codes}). Sessions stay in the trash for only 7 days, so upgrade Miyu to the latest version soon and then run the migration again."
        )
    },
    present: |n| {
        format!(
            "{n} of the sessions had been migrated before; they were not imported again and their content is unchanged."
        )
    },
    unmapped: |n| {
        format!(
            "{n} session(s) had an unmapped persona and were imported as sessions with no persona."
        )
    },
    replay_only: |n| {
        format!(
            "{n} turn(s) only had a display transcript: tools were rebuilt from it, and their arguments and output had been cut by the old version."
        )
    },
    evicted: |n| format!("{n} turn(s) pushed out of context were put back into their sessions."),
    unknown: |n| {
        format!(
            "{n} group message(s) could not be tied to a sender and are recorded as qq:unknown."
        )
    },
    tool_blocks: |n| format!("{n} picture(s) or file(s) were attached after tool results."),
    unplaced: |n| {
        format!(
            "{n} picture(s) or file(s) from tools did not match a call (the tool details of that turn are gone, for example in turns pushed out of context); they were not attached and stay in the archive."
        )
    },
    unwritten: |n| {
        format!(
            "{n} attachment(s), tool output file(s) or working folder(s) could not be written into the new data root; the originals are in the archive."
        )
    },
    questions: |n| format!("{n} question(s) were written as ask_user."),
};

static RECORDS_ZH: Records = Records {
    format: "SQLite（user_version 4）：messages 一行一条（platform onebot、account_id 机器人号、conversation_kind group/private、conversation_id、message_id、sender_id、sender_name、text、media_json、mentions_json、reply_to_message_id、is_bot、sent_at 秒、recalled_at 秒），recalls 撤回（operator_id），context_boundaries 不迁",
    none: "旧根里没有 QQ 消息记录。",
    wrong_version: |version| format!("消息记录库不是第 {version} 版，整库留在压缩包里。"),
    unreadable: |error| format!("消息记录库读不了：{error}"),
    cannot_write: |file, error| format!("写不了 {}：{error}", file.display()),
    converted: |messages, recalls, file| {
        format!(
            "转出 {messages} 条消息、{recalls} 件撤回（消息不在了的那几次），写在 `{}`。",
            file.display()
        )
    },
    foreign: |n| format!("{n} 条不是 QQ 的没转。"),
    added: |messages, events| format!("im 新收了 {messages} 条消息、{events} 件群事件"),
    same: |same, taken| {
        format!(
            "；{same} 条 im 里本来就有（新 im 并行接过的、以前导过的），{taken} 条编号被别的消息占了、留着 im 里的"
        )
    },
    full_stop: "。",
    refused: |first, command| {
        format!("im 没导（{first}）。装上 im 以后（或者照它说的改好以后）跑：`{command}`。")
    },
    cannot_run: |error, command| format!("跑不了 im（{error}）。装上 im 以后跑：`{command}`。"),
};

static RECORDS_EN: Records = Records {
    format: "SQLite (user_version 4): messages, one row per message (platform onebot, account_id the bot's number, conversation_kind group/private, conversation_id, message_id, sender_id, sender_name, text, media_json, mentions_json, reply_to_message_id, is_bot, sent_at seconds, recalled_at seconds), recalls (operator_id); context_boundaries is not migrated",
    none: "No QQ message records in the old root.",
    wrong_version: |version| {
        format!(
            "The message record database is not version {version}; the whole database stays in the archive."
        )
    },
    unreadable: |error| format!("Cannot read the message record database: {error}"),
    cannot_write: |file, error| format!("Cannot write {}: {error}", file.display()),
    converted: |messages, recalls, file| {
        format!(
            "Converted {messages} message(s) and {recalls} recall(s) (of messages that are gone) into `{}`.",
            file.display()
        )
    },
    foreign: |n| format!(" {n} message(s) not from QQ were not converted."),
    added: |messages, events| {
        format!(" im took in {messages} new message(s) and {events} group event(s)")
    },
    same: |same, taken| {
        format!(
            "; {same} were already in im (received by the new im in parallel, or imported before), {taken} had ids taken by other messages and im keeps its own"
        )
    },
    full_stop: ".",
    refused: |first, command| {
        format!(
            " im did not import them ({first}). After installing im (or fixing what it says), run: `{command}`."
        )
    },
    cannot_run: |error, command| {
        format!(" Cannot run im ({error}). After installing im, run: `{command}`.")
    },
};

/// 照语言挑会话的字。
#[must_use]
pub fn sessions(language: Language) -> &'static Sessions {
    language.pick(&SESSIONS_ZH, &SESSIONS_EN)
}

/// 照语言挑 QQ 消息记录的字。
#[must_use]
pub fn records(language: Language) -> &'static Records {
    language.pick(&RECORDS_ZH, &RECORDS_EN)
}
