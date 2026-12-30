//! 只允许受信构建者控制授权和签发。工程配置可指定游戏外观，不能选择启动模板或执行命令。
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use xgc_asset::{game, publisher};
use xgc_host::{
    build::WindowsBuild,
    build_progress::{Event, Stage},
};
use xgc_store::{NativePluginGrant, ProjectSession};

mod resources;

const USAGE: &str = "用法：xgc export-game <工程> [输出目录] [--publisher-key <私钥>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…";
const NOTICES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/game-licenses.txt"));

struct Options {
    root: PathBuf,
    output: Option<PathBuf>,
    key: Option<PathBuf>,
    revision: Option<String>,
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
            revision: None,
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
                "--expect-settings" if options.revision.is_none() => options.revision = Some(arg),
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

fn export(options: Options) -> Result<(), String> {
    if !cfg!(target_arch = "x86_64") {
        return Err("仅支持 Windows x86_64".into());
    }
    let editor = options.revision.is_some();
    let start = |phase| {
        if editor {
            crate::check_cmd::notify(Event::Started(phase));
        }
    };
    start(Stage::Prepare);
    let session = ProjectSession::open(&options.root).map_err(|e| e.to_string())?;
    let root = session.root();
    let manifest = session.manifest();
    let document = session.windows_profile().map_err(|e| e.to_string())?;
    if let Some(expected) = &options.revision {
        if document.revision(&session) != *expected {
            return Err("settings.changed".into());
        }
    }
    let profile = document.profile();
    let plan = WindowsBuild::resolve(&session, profile)?;
    let mut app = plan.app;
    app.grants = options.grants.iter().cloned().collect();
    let name = plan.executable;
    let version = resources::version(plan.version);
    let output = options.output.unwrap_or(plan.directory);
    let icon = plan.icon;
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
    let license = session
        .build_file("PROJECT-LICENSES.txt", 8 * 1024 * 1024)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let license =
        std::str::from_utf8(&license).map_err(|e| format!("PROJECT-LICENSES.txt：{e}"))?;
    let report = game::publish(root, &output, &manifest.game_id, |temp, dir| {
        if crate::check_cmd::check(Some(root.to_str().ok_or("工程路径无效")?), editor)
            != ExitCode::SUCCESS
        {
            return Err("工程体检失败，请修复后再导出".into());
        }
        start(Stage::Package);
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
        start(Stage::TestLaunch);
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
        if options.revision.is_some()
            && !document.matches_disk(&session).map_err(|e| e.to_string())?
        {
            return Err("settings.changed".into());
        }
        start(Stage::Publish);
        Ok(app)
    })?;
    if options.revision.is_some() {
        println!(
            "export-report: {}",
            serde_json::to_string(&report).map_err(|e| e.to_string())?
        );
    }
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
