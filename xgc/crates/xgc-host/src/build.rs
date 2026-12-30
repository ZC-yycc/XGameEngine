//! CLI 生成可执行文件和编辑器预览配置时使用相同的工程默认值及格式校验。
use std::path::PathBuf;
use xgc_asset::game::GameLaunch;
use xgc_base::path::normalize_project_relative;
use xgc_store::{project::WindowsProfile, ProjectSession};

pub struct WindowsBuild {
    pub app: GameLaunch,
    pub executable: String,
    pub version: [u16; 3],
    pub directory: PathBuf,
    pub icon: Option<Vec<u8>>,
    pub startup: String,
}

impl WindowsBuild {
    pub fn resolve(session: &ProjectSession, profile: &WindowsProfile) -> Result<Self, String> {
        if profile
            .platform
            .as_deref()
            .is_some_and(|p| p != "windows-x86_64")
        {
            return Err("platform: Only windows-x86_64 is supported.".into());
        }
        let manifest = session.manifest();
        let app = GameLaunch {
            name: profile
                .name
                .clone()
                .unwrap_or_else(|| manifest.name.clone()),
            version: profile.version.clone().unwrap_or_else(|| "1.0.0".into()),
            icon: profile.icon.is_some(),
            diagnostics: profile.diagnostics,
            package: String::new(),
            index: String::new(),
            publisher: None,
            grants: Vec::new(),
        };
        let executable = app
            .executable()
            .map_err(|_| "Use a valid application name without a path or .exe.")?;
        let invalid = "Enter a version with three numbers from 0 to 65535.";
        let parts = app
            .version
            .split('.')
            .map(str::parse::<u16>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid)?;
        let version = parts.try_into().map_err(|_| invalid)?;
        let folder = profile
            .output
            .clone()
            .unwrap_or_else(|| format!("{}-Windows", app.name));
        if folder.starts_with('.')
            || folder.contains(['/', '\\'])
            || normalize_project_relative(&folder).as_deref() != Ok(&folder)
        {
            return Err("Use a single output folder name without a path.".into());
        }
        let directory = xgc_store::project::containing_release(session.manifest_path())
            .map_or_else(
                || session.root().with_file_name(&folder),
                |kit| kit.with_file_name("Games").join(&folder),
            );
        let icon = profile
            .icon
            .as_deref()
            .map(|path| {
                let bytes = session
                    .build_file(path, 4 * 1024 * 1024)
                    .ok()
                    .flatten()
                    .ok_or("Choose an icon inside the project (4 MiB maximum).")?;
                xgc_render::windows_icon(&bytes)
                    .map_err(|_| "Use a static 256 x 256 RGBA8 PNG icon.")
            })
            .transpose()?;
        let (_, scene) = manifest
            .scene_catalog
            .select(profile.scene.as_deref())
            .map_err(|_| {
                format!(
                    "Unregistered startup scene: {}",
                    profile.scene.as_deref().unwrap_or_default()
                )
            })?;
        Ok(Self {
            app,
            executable,
            version,
            directory,
            icon,
            startup: scene.to_owned(),
        })
    }
}
