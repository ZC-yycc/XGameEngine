//! `xgc-editor` 入口：打开项目、登记场景或独立世界，授权仅供本进程 Play。

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use xgc_host::native::NativePluginTrust;
use xgc_store::NativePluginGrant;

const USAGE: &str = "用法：xgc-editor [项目目录 | project.xgc | 世界.json] [--headless | --ui-shot <PNG>] [--ui-size <宽>x<高>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…";
type ParsedArgs = (
    Option<PathBuf>,
    bool,
    Option<(PathBuf, u32, u32)>,
    Vec<NativePluginGrant>,
);

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<ParsedArgs, String> {
    let mut path = None;
    let mut headless = false;
    let mut ui_shot = None;
    let mut ui_size = (1280, 720);
    let mut ui_size_set = false;
    let mut grants = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--headless" {
            if headless {
                return Err("--headless 只能指定一次".into());
            }
            headless = true;
        } else if arg == "--ui-shot" {
            if ui_shot.is_some() {
                return Err("--ui-shot 只能指定一次".into());
            }
            let value = args.next().ok_or("--ui-shot 需要 PNG 输出路径")?;
            ui_shot = Some(PathBuf::from(value));
        } else if arg == "--ui-size" {
            if ui_size_set {
                return Err("--ui-size 只能指定一次".into());
            }
            let value = args.next().ok_or("--ui-size 需要 WxH")?;
            let value = value.to_str().ok_or("--ui-size 必须是 ASCII 的 WxH")?;
            let (width, height) = value
                .split_once('x')
                .or_else(|| value.split_once('X'))
                .ok_or("--ui-size 必须是 WxH")?;
            let width = width
                .parse::<u32>()
                .map_err(|_| "--ui-size 宽度无效".to_string())?;
            let height = height
                .parse::<u32>()
                .map_err(|_| "--ui-size 高度无效".to_string())?;
            if width == 0 || height == 0 {
                return Err("--ui-size 必须是正整数".into());
            }
            ui_size = (width, height);
            ui_size_set = true;
        } else if arg == "--trust-native-plugin" {
            let value = args
                .next()
                .ok_or("--trust-native-plugin 需要 DLL 和描述的 SHA-256")?;
            grants.push(
                value
                    .to_str()
                    .ok_or("--trust-native-plugin 摘要必须是小写十六进制")?
                    .parse()
                    .map_err(|err| format!("--trust-native-plugin：{err}"))?,
            );
        } else if path.is_none() && !arg.to_string_lossy().starts_with("--") {
            path = Some(PathBuf::from(arg));
        } else {
            return Err(format!("未知或多余的参数：{}", arg.to_string_lossy()));
        }
    }
    if path.is_none() && !grants.is_empty() {
        return Err("--trust-native-plugin 需要打开项目或登记场景".into());
    }
    if headless && ui_shot.is_some() {
        return Err("--headless 与 --ui-shot 不能同时使用".into());
    }
    if ui_size_set && ui_shot.is_none() {
        return Err("--ui-size 需要和 --ui-shot 一起使用".into());
    }
    Ok((
        path,
        headless,
        ui_shot.map(|output| (output, ui_size.0, ui_size.1)),
        grants,
    ))
}

fn main() -> ExitCode {
    let (path, headless, ui_shot, grants) = match parse(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(err) => {
            eprintln!("{err}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Some((output, width, height)) = ui_shot {
        match xgc_editor::ui_shot(path, width, height, output) {
            Ok(report) => {
                println!("{report}");
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("编辑器截图失败：{err}");
                return ExitCode::from(2);
            }
        }
    }
    if headless {
        match xgc_editor::headless_check(path) {
            Ok(report) => {
                println!("xgc-editor headless {report}");
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("编辑器无头检查失败：{err}");
                return ExitCode::from(2);
            }
        }
    }
    // SAFETY: 摘要仅来自启动者的显式参数，项目文件和编辑器状态不授予权限。
    let trust = unsafe { NativePluginTrust::from_explicit_grants(&grants) };
    match xgc_editor::run(path, trust) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("编辑器启动失败：{err}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_requires_explicit_digest_pairs_and_one_path() {
        let parse_args = |args: &[&str]| parse(args.iter().copied().map(OsString::from));
        let (path, headless, ui_shot, grants) = parse_args(&[]).unwrap();
        assert!(path.is_none() && !headless && ui_shot.is_none() && grants.is_empty());
        let first = format!("{}:{}", "a".repeat(64), "b".repeat(64));
        let second = format!("{}:{}", "c".repeat(64), "d".repeat(64));
        let flag = "--trust-native-plugin";
        let (path, headless, ui_shot, grants) =
            parse_args(&["--headless", flag, &first, "一个 项目", flag, &second]).unwrap();
        assert_eq!(path, Some(PathBuf::from("一个 项目")));
        assert!(headless);
        assert!(ui_shot.is_none());
        assert_eq!(grants, [first.parse().unwrap(), second.parse().unwrap()]);
        let (path, headless, ui_shot, grants) = parse_args(&[
            "--ui-shot",
            "out.png",
            "--ui-size",
            "1440x900",
            "project.xgc",
        ])
        .unwrap();
        assert_eq!(path, Some(PathBuf::from("project.xgc")));
        assert!(!headless && grants.is_empty());
        assert_eq!(ui_shot, Some((PathBuf::from("out.png"), 1440, 900)));
        for args in [
            &["project.xgc", flag][..],
            &["project.xgc", flag, "not-a-pair"][..],
            &[flag, &first][..],
            &["project.xgc", "unexpected.json"][..],
            &["--headless", "--headless"][..],
            &["--ui-size", "1440x900"][..],
            &["--headless", "--ui-shot", "out.png"][..],
        ] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
    }
}
