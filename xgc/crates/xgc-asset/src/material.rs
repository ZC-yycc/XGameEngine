//! `.mat` 材质资产。烹制、运行时和渲染共用定义与项目着色器解析规则。
//!
//! 材质按「模型材质 → `MaterialAsset` → 逐实体覆盖」叠加。基色都是
//! **乘子**，metallic / roughness 由资产替换模型值，再按实体的覆盖位分别替换。

use crate::AssetPaths;
use serde::Deserialize;
use xgc_base::path::normalize_project_relative;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceBinding {
    /// 引用项目着色器目录内具有唯一身份的 WGSL。
    pub source: String,
    /// 传入作者表面函数的线性强度，范围 0..=1。
    pub strength: f32,
}

/// 一份共享材质（对应磁盘上的 `Resources/Materials/*.mat`）。
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MaterialAsset {
    /// 基础色乘子（线性 RGBA）；缺省白色 = 不改模型原色。
    #[serde(default = "white")]
    pub base_color: [f32; 4],
    /// 金属度（0 = 绝缘体，1 = 金属）；后续 BRDF 切片消费。
    #[serde(default)]
    pub metallic: f32,
    /// 粗糙度（0 = 镜面，1 = 完全漫反射）；后续 BRDF 切片消费。
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    pub shader: Option<SurfaceBinding>,
    pub maps: Option<crate::MaterialMaps>,
}

fn white() -> [f32; 4] {
    [1.0; 4]
}

fn default_roughness() -> f32 {
    0.45
}

impl Default for MaterialAsset {
    fn default() -> Self {
        Self {
            base_color: white(),
            metallic: 0.0,
            roughness: default_roughness(),
            shader: None,
            maps: None,
        }
    }
}

impl MaterialAsset {
    /// 解析 `.mat` 文本（RON）。坏文本返回错误，由调用方决定降级策略。
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let asset: Self = ron::from_str(text).map_err(|error| format!("{error}"))?;
        if let Some(maps) = &asset.maps {
            maps.validate()?;
        }
        if let Some(shader) = &asset.shader {
            if xgc_base::path::parse_guid_reference(&shader.source).is_none() {
                return Err(format!(
                    "shader.source 需要 guid:// 引用：{}",
                    shader.source
                ));
            }
            if !(0.0..=1.0).contains(&shader.strength) {
                return Err("shader.strength 须为 0 到 1 的有限数".into());
            }
        }
        Ok(asset)
    }

    /// 加载边界清洗：NaN / 无穷换成缺省值，金属度 / 粗糙度夹到 0..1。
    ///
    /// 在上传前清理坏数值，避免传入 GPU，
    /// 存盘数据本身不在这里改写。
    pub fn sanitized(mut self) -> Self {
        for channel in &mut self.base_color {
            if !channel.is_finite() {
                *channel = 1.0;
            }
        }
        if !self.metallic.is_finite() {
            self.metallic = 0.0;
        }
        if !self.roughness.is_finite() {
            self.roughness = default_roughness();
        }
        self.metallic = self.metallic.clamp(0.0, 1.0);
        self.roughness = self.roughness.clamp(0.0, 1.0);
        self
    }
}

impl AssetPaths {
    /// 返回实际项目相对路径和本次读取的原文。只按唯一 GUID 直达，不套用模型搜索路径。
    pub fn read_surface(&self, reference: &str) -> Result<(String, String), String> {
        let root = self
            .shader_root
            .as_deref()
            .ok_or("项目未声明 content.shaders")?;
        let dir =
            normalize_project_relative(root).map_err(|err| format!("content.shaders：{err}"))?;
        let path = self
            .catalog
            .as_ref()
            .ok_or("着色器缺少资产目录")?
            .resolve_unique(reference)?;
        let relative = self.relative(path)?;
        if !relative.starts_with(&format!("{dir}/"))
            || !relative.ends_with(".wgsl")
            || normalize_project_relative(&relative).as_deref() != Ok(relative.as_str())
        {
            return Err(format!("着色器 {relative} 必须在 {dir}/ 内并以 .wgsl 结尾"));
        }
        if self.manifest.is_none() {
            let shader_dir = self
                .root()
                .join(&dir)
                .canonicalize()
                .map_err(|e| format!("{dir}：{e}"))?;
            let base = self
                .root()
                .canonicalize()
                .map_err(|e| format!("{dir}：{e}"))?;
            let file = path
                .canonicalize()
                .map_err(|e| format!("{relative}：{e}"))?;
            if !shader_dir.starts_with(base) || !file.starts_with(shader_dir) {
                return Err(format!("着色器链接越界：{relative}"));
            }
        }
        let bytes = self
            .read_file(path)
            .map_err(|err| format!("{relative}：{err}"))?;
        let source = String::from_utf8(bytes).map_err(|e| format!("{relative} 不是 UTF-8：{e}"))?;
        Ok((relative, source))
    }
}
