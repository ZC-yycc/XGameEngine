//! 工程级 Inspector / MCP 对照共用编号与文件名，覆盖超出双精度整数范围的实体。
use xgc_base::EntityId;
pub(crate) const SCENE: &str = "scenes/main.json";
pub(crate) const MANIFEST: &str = "project.xgc";
pub(crate) const INSTANCE_ID: EntityId = EntityId::from_raw(9_007_199_254_740_993);
pub(crate) const SCENE_NEXT_ID: u64 = INSTANCE_ID.raw() + 10;
pub(crate) const PROJECT_NEXT_ID: u64 = INSTANCE_ID.raw() + 100;
