//! 同进程并行测试可能拿到同一时钟值。先独占目录再写脚本，写入失败也由持有者清理。
#[path = "../../../../tests/support/scratch.rs"]
mod scratch;
pub(super) use scratch::Scratch;

impl Scratch {
    pub(super) fn with_scripts(self, files: &[(&str, &str)]) -> Self {
        for &(name, contents) in files {
            std::fs::write(self.0.join(name), contents).unwrap();
        }
        self
    }
}
