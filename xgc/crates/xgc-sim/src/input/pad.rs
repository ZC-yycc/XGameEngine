//! 游戏动作、原生窗口和回放共用的手柄状态。保存整数采样，读取时统一处理死区。
use std::collections::BTreeSet;

macro_rules! pad_names {
    ($name:ident { $($variant:ident => $script:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn parse(name: &str) -> Option<Self> {
                match name { $(stringify!($variant) => Some(Self::$variant),)+ _ => None }
            }
            pub fn script_name(self) -> &'static str {
                match self { $(Self::$variant => $script,)+ }
            }
        }
    };
}

pad_names!(PadButton {
    South => "south", East => "east", West => "west", North => "north",
    LeftBumper => "left_bumper", RightBumper => "right_bumper",
    LeftTrigger => "left_trigger", RightTrigger => "right_trigger",
    Select => "select", Start => "start", LeftStick => "left_stick", RightStick => "right_stick",
    DpadUp => "dpad_up", DpadDown => "dpad_down", DpadLeft => "dpad_left", DpadRight => "dpad_right",
});

pad_names!(PadAxis {
    LeftX => "left_x", LeftY => "left_y", RightX => "right_x", RightY => "right_y",
    LeftTrigger => "left_trigger", RightTrigger => "right_trigger",
});

impl PadAxis {
    /// 摇杆按二维向量长度判断，扳机按单轴值判断。单位都是设备整数采样。
    pub fn dead_zone(self) -> i16 {
        match self {
            Self::LeftX | Self::LeftY => 7849,
            Self::RightX | Self::RightY => 8689,
            Self::LeftTrigger | Self::RightTrigger => 30,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PadState {
    buttons: BTreeSet<PadButton>,
    axes: [i16; PadAxis::ALL.len()],
}

impl PadState {
    pub fn is_neutral(&self) -> bool {
        self.buttons.is_empty() && PadAxis::ALL.iter().all(|&axis| self.axis(axis) == 0.)
    }

    pub fn buttons(&self) -> &BTreeSet<PadButton> {
        &self.buttons
    }

    pub fn set_button(&mut self, button: PadButton, down: bool) {
        match button {
            PadButton::LeftTrigger => {
                self.axes[PadAxis::LeftTrigger as usize] = if down { 255 } else { 0 }
            }
            PadButton::RightTrigger => {
                self.axes[PadAxis::RightTrigger as usize] = if down { 255 } else { 0 }
            }
            _ => {}
        }
        self.update_button(button, down);
    }

    fn update_button(&mut self, button: PadButton, down: bool) {
        if down {
            self.buttons.insert(button);
        } else {
            self.buttons.remove(&button);
        }
    }

    /// 扳机使用原始 0..255，摇杆为有符号 16 位，向右、向上为正。
    pub fn set_axis(&mut self, axis: PadAxis, value: i16) -> Result<(), &'static str> {
        let trigger = match axis {
            PadAxis::LeftTrigger => Some(PadButton::LeftTrigger),
            PadAxis::RightTrigger => Some(PadButton::RightTrigger),
            _ => None,
        };
        if let Some(button) = trigger {
            if !(0..=255).contains(&value) {
                return Err("扳机范围为 0 到 255");
            }
            self.update_button(button, value > axis.dead_zone());
        }
        self.axes[axis as usize] = value;
        Ok(())
    }

    pub fn raw_axis(&self, axis: PadAxis) -> i16 {
        self.axes[axis as usize]
    }

    pub fn axis(&self, axis: PadAxis) -> f32 {
        use PadAxis::*;
        let raw = |axis| f32::from(self.raw_axis(axis));
        let dead = f32::from(axis.dead_zone());
        let (x, y) = match axis {
            LeftX | LeftY => (raw(LeftX), raw(LeftY)),
            RightX | RightY => (raw(RightX), raw(RightY)),
            LeftTrigger | RightTrigger => return (raw(axis) - dead).max(0.) / (255. - dead),
        };
        // 圆形死区外重新铺满单位圆，斜推时方向不变，满幅不会超过 1。
        let length = x.hypot(y);
        if length <= dead {
            return 0.;
        }
        let strength = ((length - dead) / (32767. - dead)).min(1.);
        raw(axis) / length * strength
    }
}
