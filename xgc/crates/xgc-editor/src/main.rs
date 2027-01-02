//! 无头检查、只读截图和编辑窗口共用参数检查。只有编辑窗口加载个人布局。
use std::{ffi::OsString, path::PathBuf, process::ExitCode};
use xgc_editor::native::{desktop, fonts};
use xgc_host::native::NativePluginTrust;
use xgc_store::NativePluginGrant;

const USAGE: &str =
    "Usage: xgc-editor [PATH] [--trust-native-plugin DLL_SHA256:DESCRIPTOR_SHA256]... [--headless | --ui-shot PNG [--ui-size WxH]] | --font-licenses";

#[derive(Debug, PartialEq)]
enum Mode {
    Edit(Vec<NativePluginGrant>),
    Check,
    Shot(PathBuf, [u32; 2]),
    Licenses,
}

fn parse(
    args: impl IntoIterator<Item = OsString>,
) -> Result<(Mode, Option<PathBuf>), &'static str> {
    let mut args = args.into_iter();
    let mut check = false;
    let mut grants = Vec::new();
    let (mut path, mut shot, mut size) = (None, None, None);
    let valid = |s: &OsString| !s.is_empty() && !s.to_string_lossy().starts_with('-');
    while let Some(arg) = args.next() {
        if arg == "--font-licenses"
            && grants.is_empty()
            && path.is_none()
            && !check
            && shot.is_none()
            && size.is_none()
            && args.next().is_none()
        {
            return Ok((Mode::Licenses, None));
        } else if arg == "--trust-native-plugin" {
            let grant = args.next().ok_or("Supply both plugin digests.")?;
            grants.push(grant.to_str().and_then(|s| s.parse().ok()).ok_or(
                "Use two lowercase SHA-256 digests separated by a colon for --trust-native-plugin.",
            )?);
        } else if arg == "--headless" && !check {
            check = true;
        } else if arg == "--ui-shot" && shot.is_none() {
            shot = Some(PathBuf::from(
                args.next()
                    .filter(valid)
                    .ok_or("Choose a PNG output path.")?,
            ));
        } else if arg == "--ui-size" && size.is_none() {
            let invalid = "Supply a positive image size such as 1280x720.";
            let text = args.next().ok_or(invalid)?;
            let (w, h) = text
                .to_str()
                .and_then(|s| s.split_once(['x', 'X']))
                .ok_or(invalid)?;
            let pixels = |s: &str| {
                s.parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0 && s.bytes().all(|c| c.is_ascii_digit()))
                    .ok_or(invalid)
            };
            size = Some([pixels(w)?, pixels(h)?]);
        } else if valid(&arg) && path.is_none() {
            path = Some(PathBuf::from(arg));
        } else {
            return Err("Unexpected argument.");
        }
    }
    if !grants.is_empty() && path.is_none() {
        return Err("Choose a project or registered scene for --trust-native-plugin.");
    }
    // 启动脚本也向只读命令传入摘要。检查和截图只校验参数格式，不把授权交给文档。
    let mode = match (check, shot, size) {
        (true, Some(_), _) => return Err("Choose either --ui-shot or --headless."),
        (_, None, Some(_)) => return Err("--ui-size requires --ui-shot."),
        (false, Some(output), size) => Mode::Shot(output, size.unwrap_or([1280, 720])),
        (true, None, None) => Mode::Check,
        (false, None, None) => Mode::Edit(grants),
    };
    Ok((mode, path))
}

fn main() -> ExitCode {
    let (mode, path) = match parse(std::env::args_os().skip(1)) {
        Ok(request) => request,
        Err(err) => {
            eprintln!("{err}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (label, result) = match mode {
        Mode::Licenses => {
            print!("{}", fonts::LICENSES);
            return ExitCode::SUCCESS;
        }
        Mode::Check => (
            "Headless check",
            xgc_editor::headless_check(path).map(|report| println!("xgc-editor headless {report}")),
        ),
        Mode::Shot(output, size) => (
            "Screenshot",
            desktop::shot(path, size, &output).map(|()| {
                println!(
                    "xgc-editor ui-shot {}x{} {}",
                    size[0],
                    size[1],
                    output.display()
                )
            }),
        ),
        Mode::Edit(grants) => {
            // SAFETY: 仅启动者在本次命令行显式授权的 DLL、依赖、ABI 与描述可用于试玩。
            // 工程、个人布局和环境变量均不提供授权，宿主在装载前重新验证文件。
            let trust = unsafe { NativePluginTrust::from_explicit_grants(&grants) };
            ("Editor launch", desktop::open(path, trust))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{label} failed. {err}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_one_read_only_command_and_at_most_one_path() {
        let args = |items: &[&str]| parse(items.iter().map(OsString::from));
        assert_eq!(args(&["--headless"]), Ok((Mode::Check, None)));
        for items in [["--headless", "一个 项目"], ["一个 项目", "--headless"]] {
            assert_eq!(
                args(&items),
                Ok((Mode::Check, Some(PathBuf::from("一个 项目"))))
            );
        }
        for items in [
            &["--unknown"][..],
            &["--headless", ""],
            &["--headless", "--headless"],
            &["--headless", "a", "b"],
            &["--headless", "--ui-size", "1440x900"],
            &["--headless", "--trust-native-plugin", "untrusted"],
            &["--ui-shot", ""],
            &["--ui-shot", "--headless"],
            &["--ui-shot", "a.png", "--headless"],
            &["--ui-shot", "a.png", "--ui-shot", "b.png"],
            &["--ui-size", "3x4"],
            &["--ui-shot", "a.png", "--ui-size", "0x1"],
            &["--ui-shot", "a.png", "--ui-size", "1x+1"],
            &[
                "--ui-shot",
                "a.png",
                "--ui-size",
                "1280x720",
                "--ui-size",
                "1280x720",
            ],
            &["--font-licenses", "--headless"],
            &["a", "b"],
            &["a", "--trust-native-plugin", "bad"],
        ] {
            assert!(args(items).is_err(), "{items:?}");
        }
    }

    #[test]
    fn explicit_grants_belong_only_to_play_in_the_named_project() {
        let parse_args = |items: &[&str]| parse(items.iter().map(OsString::from));
        let flag = "--trust-native-plugin";
        let a = format!("{}:{}", "a".repeat(64), "b".repeat(64));
        let b = format!("{}:{}", "c".repeat(64), "d".repeat(64));
        let root = Some(PathBuf::from("一个 项目"));
        assert_eq!(
            parse_args(&[flag, &a, "一个 项目", flag, &b]),
            Ok((
                Mode::Edit(vec![a.parse().unwrap(), b.parse().unwrap()]),
                root.clone()
            ))
        );
        assert_eq!(
            parse_args(&["一个 项目", "--headless", flag, &a]),
            Ok((Mode::Check, root.clone()))
        );
        assert_eq!(
            parse_args(&["一个 项目", flag, &a, "--ui-shot", "a.png"]),
            Ok((Mode::Shot("a.png".into(), [1280, 720]), root))
        );
        for args in [
            &[flag, &a][..],
            &["project", flag],
            &["project", flag, &a.to_uppercase()],
            &[flag, &a, "--font-licenses"],
            &["project", flag, &a, flag, "bad"],
            &["--headless", flag, &a],
        ] {
            assert!(parse_args(args).is_err());
        }
    }

    #[test]
    fn graphical_requests_have_one_destination_and_one_size() {
        let args = |items: &[&str]| parse(items.iter().map(OsString::from)).unwrap();
        assert_eq!(args(&[]), (Mode::Edit(vec![]), None));
        assert_eq!(args(&["项目"]), (Mode::Edit(vec![]), Some("项目".into())));
        assert_eq!(args(&["--font-licenses"]), (Mode::Licenses, None));
        assert_eq!(
            args(&["--ui-shot", "a.png"]),
            (Mode::Shot("a.png".into(), [1280, 720]), None)
        );
        assert_eq!(
            args(&[
                "--ui-size",
                "1440X900",
                "project.xgc",
                "--ui-shot",
                "目录/a.png"
            ]),
            (
                Mode::Shot("目录/a.png".into(), [1440, 900]),
                Some("project.xgc".into())
            )
        );
    }
}
