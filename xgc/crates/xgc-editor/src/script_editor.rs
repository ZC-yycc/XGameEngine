//! 外部工具只读本机偏好。点击时逐项传递绝对路径和行号，不解析工程提供的命令。
use crate::personal;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) enum Format {
    #[default]
    Goto,
    FilePosition,
    Line,
    File,
}

impl Format {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Goto => "--goto file:line:column",
            Self::FilePosition => "file:line:column",
            Self::Line => "--line line file",
            Self::File => "File only",
        }
    }
}

#[test]
fn relative_script_uses_an_absolute_argument_and_location() {
    let relative = "src/app/project_manager/Collect.lua";
    let file = std::path::absolute(relative).unwrap();
    let name = crate::scene_ops::display_path(&file);
    assert_eq!(location(relative, Some(4)).unwrap(), format!("{name}:4:1"));
    for (format, want) in [
        (
            Format::Goto,
            vec!["--goto".to_owned(), format!("{name}:4:1")],
        ),
        (Format::FilePosition, vec![format!("{name}:4:1")]),
        (
            Format::Line,
            vec!["--line".to_owned(), "4".to_owned(), name.clone()],
        ),
        (Format::File, vec![name.clone()]),
    ] {
        let settings = Settings {
            program: "editor".into(),
            format,
        };
        let cmd = settings.command(relative, Some(4)).unwrap();
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            want.iter().map(std::ffi::OsStr::new).collect::<Vec<_>>()
        );
        assert_eq!(
            settings.command(relative, None).unwrap().get_args().next(),
            Some(std::ffi::OsStr::new(&name))
        );
    }
}

#[derive(Default, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    pub program: String,
    pub format: Format,
}

impl Settings {
    fn valid(&self) -> bool {
        let path = Path::new(&self.program);
        self.program.is_empty()
            || (self.program.len() <= 3072
                && !self.program.chars().any(char::is_control)
                && path.is_absolute()
                && (!cfg!(windows)
                    || path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))))
    }

    fn command(&self, file: &str, line: Option<usize>) -> Result<Command, &'static str> {
        let mut cmd = Command::new(&self.program);
        if let Some(dir) = Path::new(&self.program).parent() {
            cmd.current_dir(dir);
        }
        let position = line.filter(|_| matches!(self.format, Format::Goto | Format::FilePosition));
        let file = location(file, position)?;
        match (self.format, line) {
            (Format::Goto, Some(_)) => {
                cmd.arg("--goto").arg(file);
            }
            (Format::Line, Some(n)) => {
                cmd.arg("--line").arg(n.to_string()).arg(file);
            }
            _ => {
                cmd.arg(file);
            }
        }
        Ok(cmd)
    }
}

// Lua 只报告行号。列 1 是跳到行首的光标位置，不声称定位了确切字符。
pub(super) fn location(file: &str, line: Option<usize>) -> Result<String, &'static str> {
    let path = std::path::absolute(file).map_err(|_| "Cannot resolve the absolute script path.")?;
    let file = crate::scene_ops::display_path(&path);
    Ok(if let Some(n) = line {
        format!("{file}:{n}:1")
    } else {
        file
    })
}

#[derive(Default)]
pub(super) struct ScriptEditor {
    path: Option<PathBuf>,
    saved: Settings,
    pub draft: Settings,
    pub message: Option<(&'static str, bool)>,
}

impl ScriptEditor {
    pub(super) fn load(&mut self, path: PathBuf) {
        self.message = None;
        self.saved = match personal::load(&path, Settings::valid) {
            Ok(settings) => settings.unwrap_or_default(),
            Err(_) => {
                self.message = Some((
                    "Could not read editor preferences. Check the file or save a new setting.",
                    true,
                ));
                Settings::default()
            }
        };
        self.draft = self.saved.clone();
        self.path = Some(path);
    }

    pub(super) fn configured(&self) -> bool {
        !self.saved.program.is_empty()
    }

    pub(super) fn open(&self, file: &str, line: Option<usize>) -> Result<(), &'static str> {
        if !self.configured() || !Path::new(&self.saved.program).is_file() {
            return Err("Editor unavailable. Check External Tools.");
        }
        let mut child = self
            .saved
            .command(file, line)?
            .spawn()
            .map_err(|_| "Could not start the editor. Check External Tools.")?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    pub(crate) fn save(&mut self) -> (&'static str, bool) {
        if !self.draft.valid()
            || (!self.draft.program.is_empty() && !Path::new(&self.draft.program).is_file())
        {
            return ("Choose an existing executable with an absolute path.", true);
        }
        if !self
            .path
            .as_deref()
            .is_some_and(|p| personal::save(p, &self.draft))
        {
            return (
                "Cannot save editor preferences. Check access and retry.",
                true,
            );
        }
        self.saved = self.draft.clone();
        ("Editor saved", false)
    }

    pub(crate) fn can_save(&self) -> bool {
        self.path.is_some()
    }

    pub(crate) fn changed(&self) -> bool {
        self.draft != self.saved
    }

    pub(crate) fn revert(&mut self) {
        self.draft = self.saved.clone();
        self.message = None;
    }
}
