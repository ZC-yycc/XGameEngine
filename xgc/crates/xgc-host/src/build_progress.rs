//! 编辑器从 CLI 的独立诊断流读取实际阶段，工程名和普通输出不参与状态判断。
use serde::{Deserialize, Serialize};

pub const PREFIX: &str = "xgc-build: ";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Stage {
    Prepare,
    Check,
    Package,
    TestLaunch,
    Publish,
}

/// 记录体检实际走过的引用。一个文件可有多个挂载，不能用目录文件数替代依赖数。
#[derive(Debug, Serialize, Deserialize)]
pub struct Reference {
    pub document: String,
    pub entity: u64,
    pub kind: String,
    pub field: String,
    pub value: String,
    pub resolved: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Audit {
    pub references: Vec<Reference>,
    pub issues: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
pub enum Event {
    Started(Stage),
    Checked(Audit),
}
