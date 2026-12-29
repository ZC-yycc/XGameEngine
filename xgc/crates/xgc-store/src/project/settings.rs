//! 设置命令只接受可编辑字段。存档身份、插件、场景登记和实体号段始终由原会话负责。
use super::{write_manifest, ProjectContent, ProjectManifest, ProjectSession};
use crate::{Result, StoreError};
use xgc_base::layer::CollisionLayers;
use xgc_base::render_settings::{RenderQuality, ToneMapMode, MAX_EXPOSURE, MIN_EXPOSURE};

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSettings {
    pub name: String,
    pub input: Option<String>,
    pub content: ProjectContent,
    pub search_paths: Vec<String>,
    pub layers: CollisionLayers,
    pub exposure: f32,
    pub tone_map: ToneMapMode,
    pub lod_bias: f32,
    pub quality: RenderQuality,
}

impl From<&ProjectManifest> for ProjectSettings {
    fn from(p: &ProjectManifest) -> Self {
        Self {
            name: p.name.clone(),
            input: p.input.clone(),
            content: p.content.clone(),
            search_paths: p.search_paths.clone(),
            layers: p.layers.clone(),
            exposure: p.render.exposure,
            tone_map: p.render.tone_map,
            lod_bias: p.render.lod_bias,
            quality: p.quality,
        }
    }
}

impl ProjectSession {
    /// 和场景目录共享锁、冲突判定及原子替换。持锁后保留另一窗口刚领取的 ID。
    pub fn edit_settings(&mut self, settings: &ProjectSettings) -> Result<()> {
        let (_lock, current) = self.lock_current_project()?;
        self.check_configuration(&current.manifest)?;
        let mut next = current.manifest;
        let old = ProjectSettings::from(&next);
        if *settings == old {
            return Ok(());
        }
        // 只校验本次修改的范围，禁止打开选项或改名顺带把作者的其他覆盖值钳到设备档位。
        let quality = settings.quality;
        if settings.name != old.name && settings.name.chars().any(char::is_control) {
            return Err(StoreError::Format("项目名不能含有控制字符".into()));
        }
        if settings.exposure != old.exposure
            && !(MIN_EXPOSURE..=MAX_EXPOSURE).contains(&settings.exposure)
            || !settings.lod_bias.is_finite()
            || !(settings.lod_bias * quality.resolve(1).lod_scale).is_finite()
            || quality.msaa != old.quality.msaa && !matches!(quality.msaa, None | Some(1 | 4))
            || quality.shadow_resolution != old.quality.shadow_resolution
                && quality
                    .shadow_resolution
                    .is_some_and(|n| !(256..=8192).contains(&n))
            || quality.lod_scale != old.quality.lod_scale
                && quality
                    .lod_scale
                    .is_some_and(|n| !(0.05..=10.).contains(&n))
        {
            return Err(StoreError::Format("画面设置超出渲染器可用范围".into()));
        }
        next.name.clone_from(&settings.name);
        if settings.input != old.input {
            if let Some(relative) = &settings.input {
                self.resolve_input_file(relative)?;
            }
            next.input.clone_from(&settings.input);
        }
        next.content.clone_from(&settings.content);
        next.search_paths.clone_from(&settings.search_paths);
        next.layers.clone_from(&settings.layers);
        next.render.exposure = settings.exposure;
        next.render.tone_map = settings.tone_map;
        next.render.lod_bias = settings.lod_bias;
        next.quality = quality;
        next.validate()?;
        write_manifest(&self.manifest_path, &next, Some(&current.bytes))?;
        self.manifest = next;
        Ok(())
    }
}
