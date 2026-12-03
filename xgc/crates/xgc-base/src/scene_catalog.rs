//! 原生项目和游戏包共用的场景登记。入口、可加载文件和关卡顺序各有自己的含义。

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::path::{normalize_project_relative, PathDefect};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneCatalog {
    /// 脚本可见的入口路径。入口可以独立于发布顺序。
    pub entry_scene: String,
    /// 从零开始的发布顺序。空列表表示项目没有配置关卡顺序。
    pub build_order: Vec<String>,
    pub files: Vec<SceneFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFile {
    /// 规范化的项目相对身份。迁入项目沿用旧脚本引用的场景路径。
    pub scene: String,
    /// 规范化的相对文件路径。在项目清单和发布包中指向各自的世界文件。
    pub world: String,
}

impl SceneCatalog {
    /// 原生项目可直接用世界路径作为场景身份，并按需另行设置发布顺序。
    pub fn from_world_paths(
        entry_scene: impl Into<String>,
        worlds: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let files = worlds
            .into_iter()
            .map(|world| {
                let raw = world.into();
                // 让同一个校验入口为无法规范化的输入报告具体原因。
                let world = normalize_project_relative(&raw).unwrap_or(raw);
                SceneFile {
                    scene: world.clone(),
                    world,
                }
            })
            .collect();
        Self {
            entry_scene: entry_scene.into(),
            build_order: Vec::new(),
            files,
        }
    }

    pub fn find_scene(&self, raw: &str) -> Result<Option<&SceneFile>, PathDefect> {
        let scene = normalize_project_relative(raw)?;
        Ok(self.files.iter().find(|file| file.scene == scene))
    }

    /// 编辑、保存和命令行场景选择以已规范化的世界路径定位同一份登记。
    pub fn find_world(&self, world: &str) -> Option<&SceneFile> {
        self.files.iter().find(|file| file.world == world)
    }

    /// 两类宿主共用选关顺序。默认入口向 Lua 保留清单原文。
    pub fn select(&self, requested: Option<&str>) -> Result<(&SceneFile, &str), String> {
        let Some(requested) = requested else {
            let scene = self.entry_scene.as_str();
            let file = self
                .find_scene(scene)
                .map_err(|err| err.to_string())?
                .ok_or_else(|| format!("entry_scene 没有登记：{scene}"))?;
            return Ok((file, scene));
        };
        if let Some(file) = self
            .find_world(requested)
            .or_else(|| self.find_scene(requested).ok().flatten())
        {
            return Ok((file, &file.scene));
        }
        let mut matches = self.files.iter().filter(|file| {
            Path::new(&file.world)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem == requested)
        });
        match (matches.next(), matches.next()) {
            (Some(file), None) => Ok((file, &file.scene)),
            (Some(_), Some(_)) => Err(format!(
                "场景名 {requested} 匹配到多个文件，请写清单里的完整路径"
            )),
            _ => Err(format!(
                "项目清单里没有场景 {requested}；已登记：{}",
                self.files
                    .iter()
                    .map(|file| file.world.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        fn normalize(field: &str, raw: &str) -> Result<String, String> {
            normalize_project_relative(raw)
                .map_err(|defect| format!("{field} 不合法（{raw}）：{defect}"))
        }

        let mut keys = BTreeSet::new();
        let mut worlds = BTreeSet::new();
        for file in &self.files {
            let key = normalize("files.scene", &file.scene)?;
            let world = normalize("files.world", &file.world)?;
            if key != file.scene || world != file.world {
                return Err(format!(
                    "场景登记必须使用规范相对路径：{} → {}",
                    file.scene, file.world
                ));
            }
            if !keys.insert(file.scene.as_str()) {
                return Err(format!("重复登记场景：{key}"));
            }
            // 项目在大小写不敏感的文件系统上也必须能打开同一组文件。
            if !worlds.insert(world.to_lowercase()) {
                return Err(format!("多个场景登记了同一世界路径：{world}"));
            }
        }
        let entry = normalize("entry_scene", &self.entry_scene)?;
        if !keys.contains(entry.as_str()) {
            return Err(format!("entry_scene 没有登记：{entry}"));
        }
        let mut order = BTreeSet::new();
        for raw in &self.build_order {
            let key = normalize("build_order", raw)?;
            if !keys.contains(key.as_str()) {
                return Err(format!("build_order 场景没有登记：{raw}"));
            }
            if !order.insert(key) {
                return Err(format!("build_order 重复列出场景：{raw}"));
            }
        }
        Ok(())
    }
}
