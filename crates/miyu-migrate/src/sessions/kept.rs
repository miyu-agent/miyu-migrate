//! 会话附件目录里的文件（施工 MG-24）：接着聊的时候 AI 要读得到你以前传的附件、工具输出的全文和产物，内容又不该整份塞进每次
//! 请求。照新版自己的办法（`miyu_store::attachments`）：文件落在 `sessions/<会话>/attachments/` 下，跟着会话一起删、一起恢复，沙盒里也
//! 读得到；日志里的块带着它的路径。
//!
//! 路径要先写进日志，会话目录却要等核心导进去才有：先把名字定下来、字节放进暂存，导完再拷过去。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use miyu_client::places::DataRoot;
use miyu_kernel::id::SessionId;
use miyu_store::attachments;

use super::stage::Stage;

/// 一个会话要落成文件的。
pub struct Kept {
    /// 会话的附件目录。
    dir: PathBuf,
    /// 用掉的名字（小写，不分大小写的文件系统上也不撞）→ 文件名、暂存里的哪个 blob。
    files: BTreeMap<String, (String, String)>,
}

impl Kept {
    /// 会话 `id`（新编号）的。编号不合写法的是 `None`。
    pub fn new(root: &DataRoot, id: &str) -> Option<Kept> {
        let session = SessionId::parse(id).ok()?;
        Some(Kept {
            dir: attachments::dir(root, &session),
            files: BTreeMap::new(),
        })
    }

    /// 给暂存里的 `blob` 定一个文件名，交回它以后的路径。同名、内容也一样的用同一个，不一样的接 ` (2)`、` (3)`。
    pub fn place(&mut self, name: &str, blob: &str) -> String {
        let name = attachments::clean(name);
        let (stem, extension) = match name.rfind('.') {
            Some(at) if at > 0 => name.split_at(at),
            _ => (name.as_str(), ""),
        };
        let mut n = 1u64;
        let taken = loop {
            let candidate = match n {
                1 => name.clone(),
                n => format!("{stem} ({n}){extension}"),
            };
            match self.files.get(&candidate.to_lowercase()) {
                Some((taken, same)) if same == blob => break taken.clone(),
                Some(_) => n += 1,
                None => {
                    self.files.insert(
                        candidate.to_lowercase(),
                        (candidate.clone(), blob.to_string()),
                    );
                    break candidate;
                }
            }
        };
        self.dir.join(taken).to_string_lossy().into_owned()
    }

    /// 会话导进去以后，把定了名字的都拷过去；已经有的不动。交回没拷成的几个。
    pub fn write(&self, stage: &Stage) -> u64 {
        self.files
            .values()
            .filter(|(name, blob)| self.copy(stage, name, blob).is_err())
            .count() as u64
    }

    fn copy(&self, stage: &Stage, name: &str, blob: &str) -> io::Result<()> {
        let to = self.dir.join(name);
        if to.exists() {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        fs::write(&to, stage.get(blob)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_collide_and_the_files_land_in_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let stage = Stage::new(&dir.path().join("stage")).unwrap();
        let mut kept = Kept {
            dir: dir.path().join("attachments"),
            files: BTreeMap::new(),
        };
        let (one, two) = (
            stage.put("一".as_bytes()).unwrap(),
            stage.put("二".as_bytes()).unwrap(),
        );
        let named = |path: String| {
            PathBuf::from(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(named(kept.place("报告.md", &one)), "报告.md");
        assert_eq!(named(kept.place("报告.md", &one)), "报告.md", "同一份");
        assert_eq!(named(kept.place("报告.MD", &two)), "报告 (2).MD");
        assert_eq!(named(kept.place("a/b:c", &one)), "a_b_c");
        assert_eq!(kept.write(&stage), 0);
        assert_eq!(kept.write(&stage), 0, "再写一遍不动");
        let read = |name: &str| fs::read_to_string(dir.path().join("attachments").join(name));
        assert_eq!(read("报告.md").unwrap(), "一");
        assert_eq!(read("报告 (2).MD").unwrap(), "二");
        assert_eq!(read("a_b_c").unwrap(), "一");
    }
}
