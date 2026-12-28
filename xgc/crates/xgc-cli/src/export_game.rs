//! 只允许受信构建者控制授权和签发。工程配置可指定游戏外观，不能选择启动模板或执行命令。
use std::collections::BTreeSet;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde::Deserialize;
use xgc_asset::{
    game::{self, GameLaunch},
    publisher,
};
use xgc_base::{path::normalize_project_relative, render_settings::QualityPreset};
use xgc_store::{NativePluginGrant, ProjectSession};

mod resources;

const USAGE: &str = "用法：xgc export-game <工程> [输出目录] [--publisher-key <私钥>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…";
const NOTICES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/game-licenses.txt"));

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Profile {
    name: Option<String>,
    version: Option<String>,
    platform: Option<String>,
    icon: Option<String>,
    output: Option<String>,
    scene: Option<String>,
    quality: Option<QualityPreset>,
    #[serde(default)]
    diagnostics: bool,
}

struct Options {
    root: PathBuf,
    output: Option<PathBuf>,
    key: Option<PathBuf>,
    grants: BTreeSet<String>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut value = || {
            args.next()
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or(USAGE)
        };
        let root = PathBuf::from(value()?);
        let mut options = Self {
            root,
            output: None,
            key: None,
            grants: BTreeSet::new(),
        };
        let mut args = args.peekable();
        if args
            .peek()
            .is_some_and(|s| !s.starts_with("--") && !s.is_empty())
        {
            options.output = args.next().map(PathBuf::from);
        }
        while let Some(flag) = args.next() {
            let arg = args
                .next()
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or(USAGE)?;
            match flag.as_str() {
                "--publisher-key" if options.key.is_none() => {
                    options.key = Some(PathBuf::from(arg))
                }
                "--trust-native-plugin" => {
                    arg.parse::<NativePluginGrant>()
                        .map_err(|e| e.to_string())?;
                    if !options.grants.insert(arg) {
                        return Err("重复插件授权".into());
                    }
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok(options)
    }
}

// 逐段检查，避免配置从工程外读取隐私文件。额外材料只认固定文件名。
fn project_file(root: &Path, name: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
    if normalize_project_relative(name).as_deref() != Ok(name) {
        return Err(format!("工程文件路径无效：{name}"));
    }
    let mut path = root.to_path_buf();
    for part in name.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{name}：{e}")),
            Ok(m) if m.file_attributes() & 0x400 != 0 => return Err(format!("{name} 不能含链接")),
            Ok(_) => {}
        }
    }
    let file = fs::metadata(&path).map_err(|e| e.to_string())?;
    if !file.is_file() || file.len() > limit {
        return Err(format!("{name} 无效或超过大小限制"));
    }
    fs::read(path).map(Some).map_err(|e| format!("{name}：{e}"))
}

fn export(options: Options) -> Result<(), String> {
    if !cfg!(target_arch = "x86_64") {
        return Err("仅支持 Windows x86_64".into());
    }
    let session = ProjectSession::open(&options.root).map_err(|e| e.to_string())?;
    let root = session.root();
    let manifest = session.manifest();
    let profile: Profile = match project_file(root, "export.windows.json", 65536)? {
        Some(data) => {
            serde_json::from_slice(&data).map_err(|e| format!("export.windows.json：{e}"))?
        }
        None => Profile::default(),
    };
    if profile
        .platform
        .as_deref()
        .is_some_and(|p| p != "windows-x86_64")
    {
        return Err("platform 只支持 windows-x86_64".into());
    }
    let mut app = GameLaunch {
        name: profile.name.unwrap_or_else(|| manifest.name.clone()),
        version: profile.version.unwrap_or_else(|| "1.0.0".into()),
        icon: profile.icon.is_some(),
        diagnostics: profile.diagnostics,
        package: String::new(),
        publisher: None,
        grants: options.grants.iter().cloned().collect(),
    };
    let name = app.executable()?;
    let version = resources::version(&app.version)?;
    let folder = profile
        .output
        .unwrap_or_else(|| format!("{}-Windows", app.name));
    if folder.starts_with('.')
        || folder.contains(['/', '\\'])
        || normalize_project_relative(&folder).as_deref() != Ok(&folder)
    {
        return Err("output 须为工程同级的单个文件夹名".into());
    }
    let output = options.output.unwrap_or_else(|| {
        session
            .release_directory()
            .unwrap_or(root)
            .with_file_name(folder)
    });
    let icon = profile
        .icon
        .map(|path| {
            let bytes = project_file(root, &path, 4 * 1024 * 1024)
                .map_err(|e| format!("icon：{e}"))?
                .ok_or_else(|| format!("icon 不存在：{path}"))?;
            resources::icon(&bytes)
        })
        .transpose()?;
    if let Some(scene) = &profile.scene {
        manifest.scene_catalog.select(Some(scene))?;
    }
    let required: BTreeSet<_> = manifest
        .native_plugins
        .iter()
        .map(|p| format!("{}:{}", p.library_sha256, p.metadata_sha256))
        .collect();
    if options.grants != required {
        return Err("请通过 --trust-native-plugin 提供与本次原生插件逐一对应的独立授权".into());
    }
    let key = options
        .key
        .map(|p| fs::canonicalize(p).map_err(|e| format!("私钥无法读取：{e}")))
        .transpose()?;
    if key.as_ref().is_some_and(|p| p.starts_with(root)) {
        return Err("私钥必须保存在工程外".into());
    }
    let template = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("xgc-game.exe");
    if !template.is_file() {
        return Err("工具目录中缺少 xgc-game.exe，请构建 xgc-player 包".into());
    }
    let license = project_file(root, "PROJECT-LICENSES.txt", 8 * 1024 * 1024)?.unwrap_or_default();
    let license =
        std::str::from_utf8(&license).map_err(|e| format!("PROJECT-LICENSES.txt：{e}"))?;
    game::publish(root, &output, &manifest.game_id, |temp, dir| {
        if crate::check_cmd::check(Some(root.to_str().ok_or("工程路径无效")?)) != ExitCode::SUCCESS
        {
            return Err("工程体检失败，请修复后再导出".into());
        }
        crate::cook_cmd::game_package(&session, temp, profile.scene.as_deref(), profile.quality)?;
        let package = dir.join("package");
        fs::rename(temp, &package).map_err(|e| e.to_string())?;
        app.package = xgc_asset::verify_manifest(&package)
            .map_err(|e| e.join("\n"))?
            .ok_or("缺少运行包")?
            .signature;
        if let Some(key) = key {
            let public = publisher::sign_package(&package, &key, &dir.join("package.sig"))?;
            println!("publisher={public}");
            app.publisher = Some(public);
        }
        let exe = dir.join(&name);
        fs::copy(template, &exe).map_err(|e| format!("复制启动模板失败：{e}"))?;
        resources::write(&exe, &app, &version, icon.as_deref())?;
        let mut notices = NOTICES.to_vec();
        notices.extend_from_slice(license.as_bytes());
        fs::write(dir.join("LICENSES.txt"), notices).map_err(|e| e.to_string())?;
        // 用实际成品检查资源、签名、启动场景和脚本。测试存档只允许出现在暂存目录中。
        let home = dir.with_file_name("probe");
        fs::create_dir(&home).map_err(|e| e.to_string())?;
        let probe = Command::new(&exe)
            .arg("--verify")
            .current_dir(&home)
            .env("LOCALAPPDATA", &home)
            .env("APPDATA", &home)
            .output()
            .map_err(|e| format!("启动复验失败：{e}"))?;
        let stdout = String::from_utf8_lossy(&probe.stdout);
        let expected = format!("verified {} ", app.package);
        if !probe.status.success() || !stdout.lines().any(|line| line.starts_with(&expected)) {
            return Err(format!(
                "独立游戏复验失败（{}）\n{stdout}\n{}",
                probe.status,
                String::from_utf8_lossy(&probe.stderr)
            ));
        }
        Ok(app)
    })?;
    println!("export-game: {}", output.join(name).display());
    Ok(())
}

pub fn run(args: impl Iterator<Item = String>) -> ExitCode {
    let options = match Options::parse(args) {
        Ok(value) => value,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match export(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("导出失败：{e}");
            ExitCode::FAILURE
        }
    }
}
