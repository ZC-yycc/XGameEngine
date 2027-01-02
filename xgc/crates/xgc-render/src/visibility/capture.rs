//! 从主视口和阴影实际上传的组索引取样。小批次没有这一步，不能据此宣称每个像素可见。
use super::Visibility;
use crate::{draw::DrawList, RenderStats, Renderer};
use xgc_base::EntityId;

/// 一次预览请求最多返回两台相机各一份。未绘制的视图不会继承上一次的数据。
#[derive(Default)]
pub struct VisibilityCapture {
    pub game: Option<ViewVisibility>,
    pub scene: Option<ViewVisibility>,
}

pub struct ViewVisibility {
    pub instances: Vec<InstanceVisibility>,
    pub groups: usize,
    pub shadow_passes: usize,
    pub culled: usize,
    pub shadow_culled: usize,
    pub draw_calls: usize,
    pub eye: [f32; 3],
}

pub struct InstanceVisibility {
    pub entity: EntityId,
    pub position: [f32; 3],
    /// 直接提交的实例不参与组剔除。通过组测试也不代表一定有像素通过深度测试。
    pub group: Option<usize>,
    pub culled: bool,
    pub shadow_culled: usize,
}

impl Renderer {
    /// 在需要取样的那一次 render_view、render_game 或 render_preview 之前调用。
    pub fn begin_visibility_capture(&mut self) {
        self.visibility.capture = Some(VisibilityCapture::default());
    }

    /// 取出结果并停止收集。渲染报错后调用也会停止，调用方应丢弃不完整的采样。
    pub fn end_visibility_capture(&mut self) -> Option<VisibilityCapture> {
        self.visibility.capture.take()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CameraSource {
    Scene,
    Game,
}

impl Visibility {
    pub(crate) fn record(
        &mut self,
        source: CameraSource,
        list: &DrawList,
        stats: RenderStats,
        eye: [f32; 3],
    ) {
        let Some(capture) = self.capture.as_mut() else {
            return;
        };
        let mut instances: Vec<_> = list
            .items
            .iter()
            .enumerate()
            .map(|(row, item)| InstanceVisibility {
                entity: item.entity,
                position: [item.transform[12], item.transform[13], item.transform[14]],
                group: self.camera_groups.get(row).copied(),
                culled: self.camera_skips.get(row).is_some_and(|&k| k > 0),
                shadow_culled: if stats.directional_shadow_passes == 0 {
                    0
                } else {
                    self.captured_skips.get(row).copied().unwrap_or(0)
                },
            })
            .collect();
        if !self.groups.is_empty() {
            let mut kept = vec![false; self.groups.len()];
            for &group in &self.main.groups {
                kept[group] = true;
            }
            let mut shadows = vec![0; self.groups.len()];
            for cascade in self.sun.iter().take(stats.directional_shadow_passes) {
                // 整级判空时 shadow() 退回顺序索引，不应把这一层算成全部剔除。
                if cascade.count > 0 {
                    for total in &mut shadows {
                        *total += 1;
                    }
                    for &group in &cascade.groups {
                        shadows[group] -= 1;
                    }
                }
            }
            for (index, group) in self.groups.iter().enumerate() {
                for slot in group.slots.clone() {
                    let item = &mut instances[slot as usize];
                    item.group = Some(index);
                    item.culled = !kept[index];
                    item.shadow_culled = shadows[index];
                }
            }
        }
        let sample = ViewVisibility {
            instances,
            groups: self
                .camera_groups
                .iter()
                .max()
                .map_or(self.groups.len(), |id| id + 1),
            shadow_passes: stats.directional_shadow_passes,
            culled: stats.culled_instances,
            shadow_culled: stats.culled_shadow_instances,
            draw_calls: stats.draw_calls,
            eye,
        };
        match source {
            CameraSource::Scene => capture.scene = Some(sample),
            CameraSource::Game => capture.game = Some(sample),
        }
    }
}
