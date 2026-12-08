//! 实体整份替换的内部实现。

use super::{EntityData, World};

impl World {
    /// 恢复编辑器历史中的实体和值修订，返回重做需要的原状态。
    /// 调用者持有同一世界、本次字段事务之前的实体和世界修订。
    pub fn restore_entity_history(
        &mut self,
        data: &EntityData,
        revision: u64,
    ) -> Result<EntityData, String> {
        let before = self
            .entity_data(data.id)
            .ok_or_else(|| format!("实体不存在：{}", data.id))?;
        let changes = self.replaced_f32_attachments(&before, data)?;
        self.replace_entity_raw(&before, data)?;
        self.publish_f32_attachment_changes(changes);
        self.revision = revision;
        Ok(before)
    }

    pub(super) fn replace_entity_raw(
        &mut self,
        original: &EntityData,
        updated: &EntityData,
    ) -> Result<(), String> {
        let Some(key) = self.key_of(original.id) else {
            return Err(format!("实体不存在：{}", original.id));
        };
        let snapshot = self.snapshot_from_data(updated)?;
        if self.despawn_raw(key).is_none() {
            return Err(format!("移除旧实体失败：{}", original.id));
        }
        if let Err(message) = self.restore_entity_raw(snapshot) {
            if let Ok(original_snapshot) = self.snapshot_from_data(original) {
                let _ = self.restore_entity_raw(original_snapshot);
            }
            return Err(message);
        }
        Ok(())
    }
}
