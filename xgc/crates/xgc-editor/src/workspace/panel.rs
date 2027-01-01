//! 主实例和新增的同类面板使用同一个目录。显示名不参与寻址。
use std::borrow::Cow;

macro_rules! panels {
    ($($name:ident => $title:literal),* $(,)?) => {
        #[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash,serde::Serialize, serde::Deserialize)]
        pub enum Kind { $($name),* }
        impl Kind {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];
            pub fn title(self) -> &'static str {
                match self { $(Self::$name => $title),* }
            }
        }
    }
}

panels! {
    Scene => "Scene",
    Game => "Game",
    Hierarchy => "Hierarchy",
    Inspector => "Inspector",
    Assets => "Content Browser",
    Log => "Play Log",
    Occlusion => "Occlusion",
    Stats => "Stats",
    Profiler => "Profiler",
    Gizmos => "Gizmos",
    Animation => "Animation",
    Animator => "Animator",
    Lighting => "Lighting",
    Mixer => "Audio Mixer",
    Curves => "Particle Curves",
    Timeline => "Timeline",
    Loading => "Scene Loading",
    Material => "Material Editor",
    Replay => "Replay Review",
    Prefab => "Prefab Review",
    Placement => "Prefab Placement",
    Projects => "Project Manager",
    Copy => "Save Project As",
    SaveScene => "Save Scene As",
    Resources => "Resource Picker",
    Dependencies => "Dependencies",
    Import => "Asset Import",
    Changes => "Scene Changes",
    Plugins => "Native Plugins",
    Preferences => "Editor Preferences",
    Project => "Project Settings",
    Scenes => "Scene List",
    Build => "Build Profiles",
}

#[derive(
    Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct PanelId {
    pub(super) kind: Kind,
    pub(super) number: usize,
}

impl PanelId {
    pub fn kind(self) -> Kind {
        self.kind
    }

    pub fn title(self) -> Cow<'static, str> {
        let title = self.kind.title();
        if self.number == 1 {
            title.into()
        } else {
            format!("{title} {}", self.number).into()
        }
    }
}
