//! `xgc-editor` 入口：打开项目、登记场景或独立世界，授权仅供本进程 Play。

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use xgc_host::native::NativePluginTrust;
use xgc_store::NativePluginGrant;

const USAGE: &str = "Usage: xgc-editor [project-folder | project.xgc | world.json] [--headless | --ui-shot <PNG>] [--ui-size <width>x<height>] [--trust-native-plugin <DLL SHA-256>:<descriptor SHA-256>]…";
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
                return Err("Supply --headless only once".into());
            }
            headless = true;
        } else if arg == "--ui-shot" {
            if ui_shot.is_some() {
                return Err("Supply --ui-shot only once".into());
            }
            let value = args.next().ok_or("--ui-shot requires a PNG path")?;
            ui_shot = Some(PathBuf::from(value));
        } else if arg == "--ui-size" {
            if ui_size_set {
                return Err("Supply --ui-size only once".into());
            }
            let value = args.next().ok_or("--ui-size requires WxH")?;
            let value = value.to_str().ok_or("--ui-size requires ASCII WxH")?;
            let (width, height) = value
                .split_once('x')
                .or_else(|| value.split_once('X'))
                .ok_or("--ui-size must be WxH")?;
            let width = width
                .parse::<u32>()
                .map_err(|_| "Invalid --ui-size width".to_string())?;
            let height = height
                .parse::<u32>()
                .map_err(|_| "Invalid --ui-size height".to_string())?;
            if width == 0 || height == 0 {
                return Err("--ui-size requires positive integers".into());
            }
            ui_size = (width, height);
            ui_size_set = true;
        } else if arg == "--trust-native-plugin" {
            let value = args
                .next()
                .ok_or("--trust-native-plugin requires DLL and descriptor SHA-256 digests")?;
            grants.push(
                value
                    .to_str()
                    .ok_or("--trust-native-plugin requires lowercase hexadecimal digests")?
                    .parse()
                    .map_err(|err| format!("--trust-native-plugin：{err}"))?,
            );
        } else if path.is_none() && !arg.to_string_lossy().starts_with("--") {
            path = Some(PathBuf::from(arg));
        } else {
            return Err(format!(
                "Unknown or extra argument  {}",
                arg.to_string_lossy()
            ));
        }
    }
    if path.is_none() && !grants.is_empty() {
        return Err("--trust-native-plugin requires a project or registered scene".into());
    }
    if headless && ui_shot.is_some() {
        return Err("Choose either --headless or --ui-shot".into());
    }
    if ui_size_set && ui_shot.is_none() {
        return Err("--ui-size requires --ui-shot".into());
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
                eprintln!("Screenshot failed. {err}");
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
                eprintln!("Headless check failed. {err}");
                return ExitCode::from(2);
            }
        }
    }
    // SAFETY: 摘要仅来自启动者的显式参数，项目文件和编辑器状态不授予权限。
    let trust = unsafe { NativePluginTrust::from_explicit_grants(&grants) };
    match xgc_editor::run(path, trust) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Editor launch failed. {err}");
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
