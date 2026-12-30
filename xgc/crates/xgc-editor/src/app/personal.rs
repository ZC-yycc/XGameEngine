//! 仅交互窗口接入用户目录。工具、布局和最近列表分开，单项失败不会丢掉其他配置。
use super::EditorApp;
use std::{
    env,
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

pub(super) fn directory() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state")))
    };
    base.filter(|p| p.is_absolute())
        .map(|p| p.join("XGC/Editor"))
}

pub(super) enum ReadError {
    Access,
    Invalid,
}

pub(super) fn load<T: serde::de::DeserializeOwned>(
    path: &Path,
    valid: fn(&T) -> bool,
) -> Result<Option<T>, ReadError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ReadError::Access),
    };
    let mut bytes = Vec::new();
    if file
        .take(8193)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Access)?
        > 8192
    {
        return Err(ReadError::Invalid);
    }
    serde_json::from_slice(&bytes)
        .ok()
        .filter(valid)
        .map(Some)
        .ok_or(ReadError::Invalid)
}

pub(super) fn save<T: serde::Serialize>(path: &Path, value: &T) -> bool {
    serde_json::to_vec_pretty(value)
        .is_ok_and(|bytes| xgc_store::write_atomic(path, &bytes).is_ok())
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tools {
    pub snap: bool,
    pub grid: f32,
    pub angle_step: f32,
    pub scale_step: f32,
    pub orbit_speed: f32,
    pub pan_speed: f32,
    pub zoom_speed: f32,
    pub invert_y: bool,
    pub keys: [char; 4],
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            snap: true,
            grid: 0.5,
            angle_step: 15.,
            scale_step: 0.1,
            orbit_speed: 1.,
            pan_speed: 1.,
            zoom_speed: 1.,
            invert_y: false,
            keys: ['W', 'E', 'R', 'F'],
        }
    }
}

impl Tools {
    pub(super) const STEP: std::ops::RangeInclusive<f32> = 0.01..=180.;
    pub(super) const SPEED: std::ops::RangeInclusive<f32> = 0.1..=5.;

    fn valid(&self) -> bool {
        [self.grid, self.angle_step, self.scale_step]
            .iter()
            .all(|n| Self::STEP.contains(n))
            && [self.orbit_speed, self.pan_speed, self.zoom_speed]
                .iter()
                .all(|n| Self::SPEED.contains(n))
            && self
                .keys
                .iter()
                .enumerate()
                .all(|(i, key)| key.is_ascii_uppercase() && !self.keys[..i].contains(key))
    }
}

#[derive(Clone, Copy)]
pub(super) enum ToolAction {
    Startup,
    Revert,
    Save,
    Defaults,
}

impl EditorApp<'_> {
    pub(super) fn enable_tools(&mut self, path: PathBuf) {
        self.script_editor
            .load(path.with_file_name("script-editor.json"));
        self.tools_path = Some(path);
        self.tool_action(ToolAction::Startup);
    }

    pub(super) fn tool_action(&mut self, action: ToolAction) {
        let message = match action {
            ToolAction::Defaults => {
                self.tools = Tools::default();
                "Tool defaults applied for this session"
            }
            ToolAction::Save => {
                if self.tools.valid()
                    && self
                        .tools_path
                        .as_deref()
                        .is_some_and(|path| save(path, &self.tools))
                {
                    "Scene tools saved on this device"
                } else {
                    "Could not save tools. Check your settings directory and try again."
                }
            }
            ToolAction::Startup | ToolAction::Revert => {
                let Some(path) = self.tools_path.as_deref() else {
                    return;
                };
                match load(path, Tools::valid) {
                    Ok(Some(tools)) => {
                        self.tools = tools;
                        if matches!(action, ToolAction::Startup) {
                            return;
                        }
                        "Saved tools restored"
                    }
                    Ok(None) if matches!(action, ToolAction::Startup) => return,
                    Ok(None) => "No saved tools. Choose Defaults or Save Tools.",
                    Err(ReadError::Access) => {
                        "Could not read tools. Check your settings directory and try again."
                    }
                    Err(ReadError::Invalid) => {
                        "Invalid tool preferences. Use Save Tools to replace them."
                    }
                }
            }
        };
        self.status = Some(message.into());
    }
}
