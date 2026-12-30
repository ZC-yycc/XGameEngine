//! 原生项目与整包共用场景选择，回放只在显式指定时接管输入。

use std::path::Path;
use std::process::ExitCode;

use xgc_asset::publisher::PublisherProof;
use xgc_player::{replay, window, Launch, NativePluginTrust, PlayerStats};
use xgc_store::NativePluginGrant;

const USAGE: &str = "用法：xgc-player <cooked 目录 | 项目目录 | project.xgc> [帧数] [--scene <场景名>] [--replay <输入> <新输出目录> [--capture <步号,步号,...>]] [--publisher <公钥hex> <签名文件>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…";

struct Options {
    dir: String,
    frames: Option<u64>,
    scene: Option<String>,
    replay: Option<(String, String)>,
    captures: Vec<u64>,
    publisher: Option<(String, String)>,
    grants: Vec<NativePluginGrant>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let dir = args.next().ok_or(USAGE)?;
        let mut options = Self {
            dir,
            frames: None,
            scene: None,
            replay: None,
            captures: Vec::new(),
            publisher: None,
            grants: Vec::new(),
        };
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--scene" => {
                    let name = args.next().ok_or("--scene 需要一个场景名")?;
                    if name.is_empty() {
                        return Err("--scene 不能为空".into());
                    }
                    options.scene = Some(name);
                }
                "--replay" => {
                    if options.replay.is_some() {
                        return Err("--replay 只能指定一次".into());
                    }
                    let input = args.next().ok_or("--replay 需要输入路径和新输出目录")?;
                    let out = args.next().ok_or("--replay 需要新输出目录")?;
                    options.replay = Some((input, out));
                }
                "--capture" => {
                    let list = args.next().ok_or("--capture 需要逗号分隔的步号")?;
                    for step in list.split(',') {
                        options.captures.push(
                            step.parse::<u64>()
                                .map_err(|_| format!("无效截图步号：{step}"))?,
                        );
                    }
                }
                "--publisher" => {
                    if options.publisher.is_some() {
                        return Err("--publisher 只能指定一次".into());
                    }
                    let mut value = || {
                        args.next()
                            .filter(|s| !s.is_empty() && !s.starts_with("--"))
                            .ok_or("--publisher 需要公钥和签名文件")
                    };
                    options.publisher = Some((value()?, value()?));
                }
                "--trust-native-plugin" => {
                    let value = args
                        .next()
                        .ok_or("--trust-native-plugin 需要 DLL 和描述的 SHA-256")?;
                    options.grants.push(
                        value
                            .parse()
                            .map_err(|err| format!("--trust-native-plugin：{err}"))?,
                    );
                }
                _ if options.frames.is_none() => {
                    options.frames =
                        Some(arg.parse::<u64>().map_err(|_| format!("未知参数：{arg}"))?);
                }
                _ => return Err(format!("多余参数：{arg}")),
            }
        }
        if !options.captures.is_empty() && options.replay.is_none() {
            return Err("--capture 需要 --replay".into());
        }
        Ok(options)
    }
}

fn main() -> ExitCode {
    if let Some(code) = xgc_host::plugin_workspace_entry() {
        return code;
    }
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(err) => return error_exit(&err, 2),
    };
    let publisher = match options.publisher {
        Some((key, signature)) => match PublisherProof::read(&key, Path::new(&signature)) {
            Ok(proof) => Some(proof),
            Err(err) => return error_exit(&err, 1),
        },
        None => None,
    };
    let launch = match Launch::new(
        Path::new(&options.dir),
        options.scene.as_deref(),
        publisher.as_ref(),
    ) {
        Ok(launch) => launch,
        Err(err) => return error_exit(&err, 1),
    };
    // SAFETY: 这些许可只来自启动者的显式命令行参数，清单与环境变量不能提供许可。
    let trust = unsafe { NativePluginTrust::from_explicit_grants(&options.grants) };
    if let Some((input, out)) = options.replay {
        let replay = match replay::Replay::open(
            Path::new(&input),
            Path::new(&out),
            options.frames,
            options.captures,
        ) {
            Ok(replay) => replay,
            Err(err) => return error_exit(&err, 2),
        };
        return report(if options.frames.is_some() {
            replay::run_headless(launch, replay, trust)
        } else {
            window::run_replay(launch, replay, trust)
        });
    }
    match options.frames {
        Some(frames) => report(xgc_player::run_headless(launch, frames, trust)),
        None => match window::run_scene(launch, trust) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => error_exit(&format!("播放器窗口失败：{err}"), 1),
        },
    }
}

fn report(result: Result<PlayerStats, String>) -> ExitCode {
    match result {
        Ok(stats) => {
            println!(
                "xgc-player: frames={} entities={} scripts={} hash={:016x}",
                stats.frames, stats.entities, stats.scripts, stats.state_hash
            );
            ExitCode::SUCCESS
        }
        Err(err) => error_exit(&err, 1),
    }
}

fn error_exit(message: &str, code: u8) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(code)
}
