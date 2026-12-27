//! 真实挂载脚本的测试共用工作区提供的独占临时目录，目录与清理权归同一个所有者。
#[path = "../../../../tests/support/scratch.rs"]
mod scratch;
pub(crate) use scratch::Scratch;

impl Scratch {
    pub(crate) fn with_sources(files: &[(&str, &str)]) -> Self {
        let scripts = Self::new();
        for &(name, source) in files {
            scripts.write(name, source);
        }
        scripts
    }

    pub(crate) fn write(&self, path: &str, source: &str) {
        std::fs::write(self.0.join(path), source).unwrap();
    }

    pub(crate) fn runtime(&self) -> xgc_script::ScriptRuntime {
        xgc_script::ScriptRuntime::new(&self.0)
    }
}
