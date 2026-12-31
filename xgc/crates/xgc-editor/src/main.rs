//! 只读检查不要求窗口，也不接受运行本机插件的授权。
use std::{ffi::OsString, path::PathBuf, process::ExitCode};

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<PathBuf>, &'static str> {
    let mut check = false;
    let mut path = None;
    for arg in args {
        if arg == "--headless" && !check {
            check = true;
        } else if arg.is_empty() || arg.to_string_lossy().starts_with('-') || path.is_some() {
            return Err("Unexpected argument.");
        } else {
            path = Some(PathBuf::from(arg));
        }
    }
    if !check {
        return Err("The graphical editor is unavailable in this build.");
    }
    Ok(path)
}

fn main() -> ExitCode {
    let path = match parse(std::env::args_os().skip(1)) {
        Ok(path) => path,
        Err(err) => {
            eprintln!("{err}\nUsage: xgc-editor --headless [PATH]");
            return ExitCode::from(2);
        }
    };
    match xgc_editor::headless_check(path) {
        Ok(report) => {
            println!("xgc-editor headless {report}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Headless check failed. {err}");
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
        assert_eq!(args(&["--headless"]), Ok(None));
        for items in [["--headless", "一个 项目"], ["一个 项目", "--headless"]] {
            assert_eq!(args(&items), Ok(Some(PathBuf::from("一个 项目"))));
        }
        for items in [
            &[][..],
            &["proj"],
            &["--unknown"],
            &["--headless", ""],
            &["--headless", "--headless"],
            &["--headless", "a", "b"],
            &["--ui-shot", "out.png"],
            &["--headless", "--ui-size", "1440x900"],
            &["--headless", "--trust-native-plugin", "untrusted"],
        ] {
            assert!(args(items).is_err(), "{items:?}");
        }
    }
}
