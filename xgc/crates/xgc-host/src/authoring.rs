//! 编辑器和协议还原模型前共用引用检查与实际网格解码。玩家装载不依赖创作界面。
use crate::prefab::ProjectPrefabs;
use std::path::Path;
use xgc_asset::{
    authoring::{identity, visible_file},
    SearchPaths,
};
use xgc_render::Mesh;

/// 待提交计划只固定输入文件的身份与内容摘要，避免每个预览都长期持有解码后的网格。
#[derive(PartialEq)]
pub struct ModelReview {
    key: String,
    path: String,
    inputs: Vec<(String, String)>,
}

impl ModelReview {
    pub fn read(
        project: Option<&ProjectPrefabs>,
        search_paths: &[String],
        raw: &str,
    ) -> Result<Self, String> {
        let (root, path, key) = if raw.starts_with("builtin://") {
            (Path::new(""), raw.to_owned(), raw.to_owned())
        } else {
            let p = project.ok_or("Open the project to resolve model assets.")?;
            let path = xgc_asset::resolve_read_path(
                p.root(),
                raw,
                &SearchPaths::new(search_paths),
                Some(p.catalog()),
            )
            .map_err(|err| err.to_string())?;
            let path = path
                .strip_prefix(p.root())
                .ok()
                .and_then(Path::to_str)
                .ok_or("Expected a project model path.")?
                .replace('\\', "/");
            let key = identity(p.root(), &path, p.catalog())?;
            if raw.starts_with("guid://") && key != raw {
                return Err(format!("Check GUID for {path}."));
            }
            (p.root(), path, key)
        };
        let mut inputs = Vec::new();
        decode(root, &path, Some(&mut inputs))?;
        Ok(Self { key, path, inputs })
    }
}

pub fn read_model(root: &Path, path: &str) -> Result<Mesh, String> {
    decode(root, path, None)
}

fn decode(
    root: &Path,
    path: &str,
    mut inputs: Option<&mut Vec<(String, String)>>,
) -> Result<Mesh, String> {
    if path.starts_with("builtin://") {
        return xgc_render::builtin_mesh(path)
            .ok_or_else(|| format!("Unknown built-in model  {path}."));
    }
    let lower = path.to_ascii_lowercase();
    if !(lower.ends_with(".glb") || lower.ends_with(".gltf")) || !visible_file(root, path) {
        return Err("Select a readable .glb / .gltf Model file in the project".into());
    }
    let file = root.join(path);
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    if let Some(records) = &mut inputs {
        records.push((path.into(), xgc_asset::content_digest(&bytes)));
    }
    let mesh = if lower.ends_with(".gltf") {
        for dependency in xgc_asset::gltf_external_paths(path, &bytes)? {
            if !visible_file(root, &dependency) {
                return Err(format!(
                    "Missing or unreadable model dependency  {dependency}"
                ));
            }
            if let Some(records) = &mut inputs {
                let data = std::fs::read(root.join(&dependency)).map_err(|e| e.to_string())?;
                records.push((dependency, xgc_asset::content_digest(&data)));
            }
        }
        xgc_render::load_model(&file)
    } else {
        xgc_render::decode_glb(&bytes)
    }
    .map_err(|e| format!("{path}   {e}"))?;
    let count = if mesh.indices.is_empty() {
        mesh.positions.len()
    } else {
        mesh.indices.len()
    };
    if count < 3
        || count % 3 != 0
        || mesh
            .indices
            .iter()
            .any(|i| *i as usize >= mesh.positions.len())
        || mesh.positions.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(format!("{path} has no usable triangle mesh"));
    }
    Ok(mesh)
}
