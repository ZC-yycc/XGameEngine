//! 运行时、文字资源与用户偏好共用语言代码。持久化不依赖枚举序号。
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Language {
    #[default]
    SimplifiedChinese,
    TraditionalChinese,
    English,
    Japanese,
    Korean,
    Russian,
}

impl Language {
    pub const ALL: [Self; 6] = [
        Self::SimplifiedChinese,
        Self::TraditionalChinese,
        Self::English,
        Self::Japanese,
        Self::Korean,
        Self::Russian,
    ];
    pub const fn select(self, values: [&'static str; 6]) -> &'static str {
        values[self as usize]
    }
    pub const fn code(self) -> &'static str {
        self.select(["zh-CN", "zh-TW", "en", "ja", "ko", "ru"])
    }
    pub const fn native_name(self) -> &'static str {
        self.select([
            "简体中文",
            "繁體中文",
            "English",
            "日本語",
            "한국어",
            "Русский",
        ])
    }
}
impl TryFrom<String> for Language {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == value)
            .ok_or("未知语言代码")
    }
}
impl From<Language> for String {
    fn from(value: Language) -> Self {
        value.code().to_owned()
    }
}
