//! 会话内的产物只由输入字节和本项参数决定。每次导入重新读取依赖，命中时跳过编码、解码和缩略图。
use crate::assets_ops::visible_file;
use crate::assets_ops::{geometry, previews::Decoded};
use std::sync::Arc;
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use xgc_asset::content_digest;
use xgc_render::{MaterialAsset, MeshError};

#[derive(Clone, PartialEq)]
pub(crate) struct Key {
    pub files: Vec<(String, String)>,
    pub animations: bool,
}

pub(crate) struct Artifact {
    pub key: Key,
    pub bytes: Vec<u8>,
    pub image: Decoded,
    pub info: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Item {
    revision: Arc<()>,
    pub destination: String,
    pub skip_clips: bool,
    pub error: Option<String>,
    pub good: Option<Artifact>,
}

pub(crate) struct Request {
    path: String,
    animations: bool,
    prior: Option<Key>,
    revision: Arc<()>,
}

impl Item {
    pub fn invalidate(&mut self) {
        Arc::make_mut(&mut self.revision);
    }

    pub fn request(&self, path: &str) -> Request {
        Request {
            path: path.into(),
            animations: !self.skip_clips,
            revision: self.revision.clone(),
            prior: self.good.as_ref().map(|a| a.key.clone()),
        }
    }
    pub fn pending(&self) -> bool {
        self.good
            .as_ref()
            .is_some_and(|a| a.key.animations == self.skip_clips)
    }
}

#[derive(Default)]
pub(crate) struct Counts {
    pub built: usize,
    pub reused: usize,
    pub failed: usize,
    pub discarded: usize,
    pub elapsed: Duration,
}

type Output = Result<Option<Artifact>, String>;
pub(crate) struct Batch {
    rows: Vec<(Request, Output)>,
    elapsed: Duration,
}

impl Batch {
    #[cfg(test)]
    pub fn run(root: &Path, jobs: Vec<Request>) -> Self {
        Self::run_until(root, jobs, |_| true).unwrap()
    }

    pub(super) fn run_until(
        root: &Path,
        jobs: Vec<Request>,
        mut active: impl FnMut(usize) -> bool,
    ) -> Option<Self> {
        let start = Instant::now();
        let mut rows = Vec::with_capacity(jobs.len());
        for job in jobs {
            if !active(rows.len()) {
                return None;
            }
            let result = import(root, &job);
            rows.push((job, result));
        }
        active(rows.len()).then(|| Self {
            rows,
            elapsed: start.elapsed(),
        })
    }

    pub fn apply(self, items: &mut BTreeMap<String, Item>) -> Counts {
        let mut totals = Counts {
            elapsed: self.elapsed,
            ..Default::default()
        };
        for (job, result) in self.rows {
            // 同一相对路径可在多份工程中出现，删除重加、修改选项或先收到新结果都使旧请求失效。
            let Some(item) = items.get_mut(&job.path).filter(|item| {
                Arc::ptr_eq(&item.revision, &job.revision) && item.skip_clips != job.animations
            }) else {
                totals.discarded += 1;
                continue;
            };
            item.invalidate();
            item.error = None;
            match result {
                Ok(Some(new)) => {
                    item.good = Some(new);
                    totals.built += 1;
                }
                Ok(None) => totals.reused += 1,
                Err(e) => {
                    item.error = Some(e);
                    totals.failed += 1;
                }
            }
        }
        totals
    }
}

fn read(root: &Path, path: &str) -> Result<Vec<u8>, String> {
    if !visible_file(root, path) {
        return Err(format!("Missing or inaccessible file   {path}"));
    }
    fs::read(root.join(path)).map_err(|_| format!("Cannot read file   {path}"))
}

type Inputs = (Key, Vec<u8>, BTreeMap<String, Vec<u8>>);
fn collect(root: &Path, job: &Request) -> Result<Inputs, String> {
    let path = &job.path;
    let source = read(root, path)?;
    let mut files = vec![(path.clone(), content_digest(&source))];
    let mut inputs = BTreeMap::new();
    if path.to_ascii_lowercase().ends_with(".gltf") {
        for dep in xgc_asset::gltf_external_paths(path, &source)
            .map_err(|_| "Invalid glTF document or external path")?
        {
            if inputs.contains_key(&dep) {
                continue;
            }
            let bytes = read(root, &dep)?;
            files.push((dep.clone(), content_digest(&bytes)));
            inputs.insert(dep, bytes);
        }
    }
    Ok((
        Key {
            files,
            animations: job.animations,
        },
        source,
        inputs,
    ))
}

fn import(root: &Path, job: &Request) -> Output {
    let (key, source, inputs) = collect(root, job)?;
    if job.prior.as_ref() == Some(&key) {
        return Ok(None);
    }
    let lower = job.path.to_ascii_lowercase();
    if lower.ends_with(".mat") {
        let text = std::str::from_utf8(&source).map_err(|_| "Expected UTF-8 material text")?;
        let mat = MaterialAsset::from_ron(text)
            .map_err(|e| format!("Invalid material   {e}"))?
            .sanitized();
        let image = Decoded::Color(mat.base_color);
        let a = mat.base_color[3];
        let info = vec![
            format!("Metallic {:.2}", mat.metallic),
            format!("Roughness {:.2}", mat.roughness),
            format!("Opacity {a:.2}"),
        ];
        return Ok(Some(Artifact {
            key,
            bytes: source,
            image,
            info,
        }));
    }
    let bytes = if lower.ends_with(".gltf") {
        xgc_render::bake_gltf(&source, job.animations, |uri| {
            let dep = xgc_asset::external_path(&job.path, uri).ok_or("Invalid external path")?;
            inputs.get(&dep).cloned().ok_or_else(|| {
                format!(
                    "Unsupported embedded data or external resource   {}",
                    uri.chars().take(80).collect::<String>()
                )
            })
        })?
    } else {
        source
    };
    let mesh = xgc_render::decode_glb(&bytes).map_err(|e| match e {
        MeshError::Missing(_) => "Missing mesh attribute or invalid resource index",
        MeshError::Unsupported(_) => "Unsupported mesh format or texture",
        MeshError::Json(_) => "Invalid GLB document",
        _ => "Invalid GLB geometry or buffer data",
    })?;
    if mesh.positions.is_empty()
        || geometry::corners(&mesh) % 3 != 0
        || mesh.positions.iter().flatten().any(|n| !n.is_finite())
        || mesh
            .indices
            .iter()
            .any(|&i| i as usize >= mesh.positions.len())
    {
        return Err("Invalid mesh positions or triangle indices".into());
    }
    let info = vec![
        format!("Vertices {}", mesh.positions.len()),
        format!(
            "Clips {}",
            mesh.animations.as_ref().map_or(0, |a| a.clips.len())
        ),
        mesh.texture.as_ref().map_or("No albedo map".into(), |t| {
            format!("Texture {} × {}", t.width, t.height)
        }),
    ];
    let image = Decoded::Image(geometry::thumbnail(&mesh));
    Ok(Some(Artifact {
        key,
        bytes,
        image,
        info,
    }))
}

/// 另存成品前重新核对全部原文，拒绝把上次可用的预览当作本次结果。
pub(crate) fn export(root: &Path, path: &str, item: &Item, output: &Path) -> Result<(), String> {
    let artifact = item
        .good
        .as_ref()
        .filter(|_| item.error.is_none())
        .ok_or("Import this asset first")?;
    if collect(root, &item.request(path))?.0 != artifact.key {
        return Err("Inputs changed. Import this asset again.".into());
    }
    let name = output
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Enter a file name")?;
    if !output.is_absolute()
        || xgc_base::path::normalize_project_relative(name).as_deref() != Ok(name)
    {
        return Err("Enter an absolute file path with a valid name".into());
    }
    let ext = if path.to_ascii_lowercase().ends_with(".mat") {
        "mat"
    } else {
        "glb"
    };
    if !output
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Err(format!("Choose a new .{ext} file"));
    }
    let parent = output
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .filter(|p| p.is_dir())
        .ok_or("Choose an existing folder")?;
    let project = root.canonicalize().map_err(|_| "Project unavailable")?;
    if parent.starts_with(&project) {
        return Err("Choose a folder outside the project".into());
    }
    let target = parent.join(name);
    if target.try_exists().unwrap_or(true) {
        return Err("File already exists or is inaccessible".into());
    }
    xgc_store::create_document(&target, &artifact.bytes)
        .map_err(|_| "Cannot create file. Check the folder and choose a new name.".into())
}
