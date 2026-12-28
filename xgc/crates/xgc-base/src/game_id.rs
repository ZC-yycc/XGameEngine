//! 游戏身份只在新建或另存独立工程时分配。包、场景和安装路径都不能替代它。
use serde::{Deserialize, Serialize};
use std::{fmt, io, str::FromStr};

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct GameId(String);

impl GameId {
    pub fn generate() -> io::Result<Self> {
        let mut bytes = [0u8; 16];
        getrandom::getrandom(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Self(format!("{:032x}", u128::from_be_bytes(bytes))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for GameId {
    type Err = &'static str;
    fn from_str(id: &str) -> Result<Self, Self::Err> {
        if id.len() != 32
            || !id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("game_id 必须是 32 位小写十六进制");
        }
        Ok(Self(id.to_owned()))
    }
}

impl TryFrom<String> for GameId {
    type Error = &'static str;
    fn try_from(id: String) -> Result<Self, Self::Error> {
        id.parse()
    }
}

impl From<GameId> for String {
    fn from(id: GameId) -> String {
        id.0
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_safe_directory_name_survives_serialization() {
        let id = GameId::generate().unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{id}\""));
        assert_eq!(serde_json::from_str::<GameId>(&json).unwrap(), id);
        for bad in [
            "",
            "..",
            "C:/Games",
            "0123456789abcdef0123456789abcde/",
            "0123456789abcdef0123456789abcdeF",
        ] {
            assert!(serde_json::from_value::<GameId>(serde_json::json!(bad)).is_err());
        }
    }
}
