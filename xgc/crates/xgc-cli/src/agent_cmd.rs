//! stdio 授权来自启动参数。JSON-RPC 和 MCP 只传递编辑、预览和回放请求。

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use xgc_agent::{Agent, Mcp};
use xgc_host::native::NativePluginTrust;
use xgc_store::{NativePluginGrant, ProjectSession};

struct Options {
    project: Option<PathBuf>,
    grants: Vec<NativePluginGrant>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut project = None;
        let mut grants = Vec::new();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--project" if project.is_none() => {
                    let path = args
                        .next()
                        .filter(|path| !path.trim().is_empty() && !path.starts_with("--"))
                        .ok_or("--project 需要项目目录或 project.xgc")?;
                    project = Some(PathBuf::from(path));
                }
                "--trust-native-plugin" => {
                    let value = args
                        .next()
                        .ok_or("--trust-native-plugin 需要 DLL 和描述的 SHA-256")?;
                    grants.push(
                        value
                            .parse()
                            .map_err(|err| format!("--trust-native-plugin：{err}"))?,
                    );
                }
                _ => return Err(format!("未知或多余的参数：{arg}")),
            }
        }
        if project.is_none() && !grants.is_empty() {
            return Err("--trust-native-plugin 需要启动者用 --project 固定原生执行项目".into());
        }
        Ok(Self { project, grants })
    }
}

pub fn serve(command: &str, args: impl Iterator<Item = String>) -> ExitCode {
    let mut args = args.peekable();
    // 验收工具可显式声明 MCP 的 stdio 传输，仍与缺省入口共用协议循环。
    if command == "mcp" && args.peek().is_some_and(|arg| arg == "stdio") {
        args.next();
    }
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(err) => {
            eprintln!("{err}\n用法：xgc {command} [--project <项目目录或 project.xgc>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…");
            return ExitCode::from(2);
        }
    };
    let mut agent = Agent::new();
    if let Some(path) = options.project.as_deref() {
        let project = match open_startup_project(path) {
            Ok(project) => project,
            Err(err) => {
                eprintln!("{err}");
                return ExitCode::from(1);
            }
        };
        // SAFETY: 只有启动者的参数授予摘要，授权命名空间取自同一次启动已校验的清单。
        let trust = unsafe { NativePluginTrust::from_explicit_grants(&options.grants) };
        agent = agent.with_native_preview(&project, trust);
    }
    if command == "mcp" {
        let mut mcp = Mcp::from_agent(agent);
        serve_lines(|line| mcp.handle_line(line))
    } else {
        serve_lines(|line| agent.handle_line(line))
    }
}

fn open_startup_project(path: &Path) -> Result<ProjectSession, String> {
    // 只读取项目清单和描述，不加载场景或执行 DLL。
    ProjectSession::open(path).map_err(|err| format!("启动项目 {} 打不开：{err}", path.display()))
}

fn serve_lines(mut handle: impl FnMut(&str) -> Option<String>) -> ExitCode {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(err) => {
                eprintln!("读取 stdin 失败：{err}");
                return ExitCode::from(1);
            }
        };
        if let Some(response) = handle(&line) {
            if writeln!(stdout, "{response}").is_err() || stdout.flush().is_err() {
                eprintln!("写入 stdout 失败");
                return ExitCode::from(1);
            }
        }
    }
    ExitCode::SUCCESS
}
