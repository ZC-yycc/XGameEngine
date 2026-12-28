//! 先判定输出形式，再打开源文件。残缺的增量参数不能触发全量覆盖或事务恢复。

use std::path::Path;
use std::process::ExitCode;

use xgc_asset::PackTarget;

use super::{command_result, cook, pack_native, pack_world, publisher, CommandResult};

pub(super) struct Destination<'a> {
    pub path: &'a Path,
    pub base_manifest: Option<&'a Path>,
}

impl Destination<'_> {
    pub fn prepare(&self, source: &Path, inputs: &[&Path]) -> Result<PackTarget, String> {
        match self.base_manifest {
            Some(base) => PackTarget::prepare_delta(source, inputs, self.path, base),
            None => PackTarget::prepare(source, inputs, self.path),
        }
    }

    // 目标文件表还包含接收端复用的内容，不能把文件表大小报告为传输量。
    pub fn report(&self, command: &str, summary: std::fmt::Arguments<'_>) {
        if self.base_manifest.is_some() {
            println!(
                "{command}: 增量目录 -> {}（目标包 {summary}）",
                self.path.display()
            );
        } else {
            println!("{command}: {summary} -> {}", self.path.display());
        }
    }
}

pub(crate) fn run(command: &str, args: impl Iterator<Item = String>) -> ExitCode {
    let args: Vec<_> = args.collect();
    command_result(match command {
        "apply-delta" => apply(&args),
        _ => build(command, &args),
    })
}

fn positional(value: &str) -> bool {
    !value.is_empty() && !value.starts_with("--")
}

fn build(command: &str, args: &[String]) -> CommandResult {
    let usage = || {
        let paths = match command {
            "cook" => "<项目根> <输出目录>",
            _ => "<项目根或 project.xgc> <输出目录>，或 xgc pack <世界.json> <项目根> <输出目录>",
        };
        (
            2,
            format!("用法：xgc {command} {paths} [--delta-from <基包 cook.json>]"),
        )
    };
    let (paths, base_manifest) = match args {
        [paths @ .., flag, base] if flag == "--delta-from" && positional(base) => {
            (paths, Some(Path::new(base)))
        }
        _ => (args, None),
    };
    // pack 的第三个位置参数也可以是路径，不能把未知选项误判为世界发布的输出目录。
    if paths.iter().any(|path| !positional(path)) {
        return Err(usage());
    }
    let (out, inputs) = paths.split_last().ok_or_else(usage)?;
    let destination = Destination {
        path: Path::new(out),
        base_manifest,
    };
    let result = match (command, inputs) {
        ("cook", [root]) => cook(Path::new(root), destination),
        ("pack", [project]) => pack_native(Path::new(project), destination),
        ("pack", [world, root]) => pack_world(Path::new(world), Path::new(root), destination),
        _ => return Err(usage()),
    };
    // 全量发布保留已有的输入文件错误码，增量命令在用法检查后统一以 1 报告读写失败。
    if base_manifest.is_some() {
        result.map_err(|(_, error)| (1, error))
    } else {
        result
    }
}

fn apply(args: &[String]) -> CommandResult {
    let usage = || {
        (2, "用法：xgc apply-delta <基包目录> <增量目录> <输出包目录> [--publisher <公钥hex> <签名文件>]".into())
    };
    let [base, delta, out, options @ ..] = args else {
        return Err(usage());
    };
    if ![base, delta, out].into_iter().all(|path| positional(path)) {
        return Err(usage());
    }
    let proof = match options {
        [] => None,
        [flag, public, signature] if flag == "--publisher" => {
            Some(publisher::read(public, signature)?)
        }
        _ => return Err(usage()),
    };
    let (manifest, warning) = xgc_asset::apply_delta(
        Path::new(base),
        Path::new(delta),
        Path::new(out),
        proof.as_ref(),
    )
    .map_err(|err| (1, format!("应用增量失败：{err}")))?;
    if let Some(warning) = warning {
        eprintln!("{warning}");
    }
    println!("apply-delta: {} 个文件 -> {out}", manifest.files.len());
    Ok(())
}
