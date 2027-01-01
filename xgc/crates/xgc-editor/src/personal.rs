//! 仅交互窗口接入用户目录。工具、布局和最近列表分开，单项失败不会丢掉其他配置。
use std::{
    env,
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 8192;

pub fn directory() -> Option<PathBuf> {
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

pub enum ReadError {
    Access,
    Invalid,
}

pub(crate) fn load<T: serde::de::DeserializeOwned>(
    path: &Path,
    valid: fn(&T) -> bool,
) -> Result<Option<T>, ReadError> {
    read_limited(path, MAX_BYTES, valid)
}

pub(crate) fn read_limited<T: serde::de::DeserializeOwned>(
    path: &Path,
    max: usize,
    valid: fn(&T) -> bool,
) -> Result<Option<T>, ReadError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ReadError::Access),
    };
    let mut bytes = Vec::new();
    if file
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Access)?
        > max
    {
        return Err(ReadError::Invalid);
    }
    serde_json::from_slice(&bytes)
        .ok()
        .filter(valid)
        .map(Some)
        .ok_or(ReadError::Invalid)
}

pub(crate) fn save<T: serde::Serialize>(path: &Path, value: &T) -> bool {
    serde_json::to_vec_pretty(value).is_ok_and(|bytes| {
        bytes.len() <= MAX_BYTES && xgc_store::write_atomic(path, &bytes).is_ok()
    })
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tools {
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
    pub(crate) const STEP: std::ops::RangeInclusive<f32> = 0.01..=180.;
    pub(crate) const SPEED: std::ops::RangeInclusive<f32> = 0.1..=5.;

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
pub enum ToolAction {
    Startup,
    Revert,
    Save,
    Defaults,
}

impl Tools {
    pub fn apply(&mut self, action: ToolAction, file: Option<&Path>) -> Option<&'static str> {
        Some(match action {
            ToolAction::Defaults => {
                *self = Tools::default();
                "Tool defaults applied for this session"
            }
            ToolAction::Save => {
                if self.valid() && file.is_some_and(|path| save(path, self)) {
                    "Scene tools saved on this device"
                } else {
                    "Could not save tools. Check your settings directory and try again."
                }
            }
            ToolAction::Startup | ToolAction::Revert => {
                let path = file?;
                match load(path, Tools::valid) {
                    Ok(Some(tools)) => {
                        *self = tools;
                        if matches!(action, ToolAction::Startup) {
                            return None;
                        }
                        "Saved tools restored"
                    }
                    Ok(None) if matches!(action, ToolAction::Startup) => return None,
                    Ok(None) => "No saved tools. Choose Defaults or Save Tools.",
                    Err(ReadError::Access) => {
                        "Could not read tools. Check your settings directory and try again."
                    }
                    Err(ReadError::Invalid) => {
                        "Invalid tool preferences. Use Save Tools to replace them."
                    }
                }
            }
        })
    }
}

#[test]
fn settings_guard_never_replaces_saved_preferences_with_an_unreadable_document() {
    let tmp = crate::scratch::Scratch::new();
    let path = tmp.0.join("prefs.json");
    assert!(save(&path, &"ok"));
    let before = std::fs::read(&path).unwrap();
    assert!(
        !save(&path, &"a".repeat(8191)),
        "写入接受了读取时会被拒绝的偏好"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(save(&path, &"a".repeat(8190)));
    assert_eq!(
        load::<String>(&path, |_| true)
            .ok()
            .flatten()
            .unwrap()
            .len(),
        8190
    );
}

#[test]
fn tool_session_reverts_only_from_valid_saved_values() {
    let tmp = crate::scratch::Scratch::new();
    let file = tmp.0.join("tools.json");
    let mut tools = Tools {
        grid: 0.25,
        keys: ['M', 'R', 'S', 'F'],
        ..Default::default()
    };
    let saved = tools.clone();
    assert!(tools
        .apply(ToolAction::Save, Some(&file))
        .unwrap()
        .contains("saved"));
    tools.apply(ToolAction::Defaults, None);
    assert_eq!(tools, Tools::default());
    tools.apply(ToolAction::Startup, Some(&file));
    assert_eq!(tools, saved);
    let good = std::fs::read(&file).unwrap();
    tools.keys[1] = 'M';
    assert!(tools
        .apply(ToolAction::Save, Some(&file))
        .unwrap()
        .contains("Could not"));
    assert_eq!(std::fs::read(&file).unwrap(), good);
    tools.apply(ToolAction::Revert, Some(&file));
    assert_eq!(tools, saved);
    std::fs::write(&file, b"broken").unwrap();
    assert!(tools
        .apply(ToolAction::Revert, Some(&file))
        .unwrap()
        .contains("Invalid"));
    assert_eq!(tools, saved);
    assert_eq!(std::fs::read(&file).unwrap(), b"broken");
}
