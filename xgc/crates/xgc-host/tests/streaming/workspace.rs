use std::ffi::OsStr;
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

pub(super) fn workspace_root() -> PathBuf {
    let root = std::env::var_os("XGC_S5_ROOT").map(PathBuf::from);
    let session = std::env::var_os("XGC_S5_SESSION");
    resolve(root.as_deref(), session.as_deref(), || {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tmp/xgc-s5")
    })
    .expect("无法定位 S5 夹具目录")
}

fn resolve(
    root: Option<&Path>,
    session: Option<&OsStr>,
    default_root: impl FnOnce() -> PathBuf,
) -> Result<PathBuf> {
    // 显式目录由采集方预建。拼错时必须在写入前失败，不能在编译机路径另建一份夹具。
    let root = match root {
        Some(path) if path.is_absolute() && path.is_dir() => path.canonicalize()?,
        Some(_) => {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "XGC_S5_ROOT 必须是已存在目录的绝对路径",
            ));
        }
        None => {
            let path = default_root();
            fs::create_dir_all(&path)?;
            path.canonicalize()?
        }
    };
    let Some(session) = session else {
        return Ok(root);
    };
    let name = session
        .to_str()
        .filter(|name| {
            name.starts_with("session-")
                && name.len() <= 80
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "XGC_S5_SESSION 名称无效"))?;
    let directory = root.join(name);
    if !directory.is_dir() || directory.canonicalize()? != directory {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "会话目录须已创建且在临时根内",
        ));
    }
    Ok(directory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn relocated_fixture_and_session_never_use_repository() {
        let sandbox = Scratch::new();
        let scratch = sandbox.0.join("moved with spaces");
        fs::create_dir(&scratch).unwrap();
        let session = scratch.join("session-offline");
        fs::create_dir(&session).unwrap();
        let offline = |path: &Path, name: Option<&str>| {
            resolve(Some(path), name.map(OsStr::new), || {
                panic!("不应访问编译机")
            })
        };
        assert_eq!(
            offline(&scratch, None).unwrap(),
            scratch.canonicalize().unwrap()
        );
        assert_eq!(
            offline(&scratch, Some("session-offline")).unwrap(),
            session.canonicalize().unwrap()
        );
        for name in ["session-missing", "session-offline/.", "session-XYZ", ""] {
            assert!(offline(&scratch, Some(name)).is_err());
        }
        let file = scratch.join("file");
        fs::write(&file, []).unwrap();
        let missing = scratch.join("missing");
        for path in [Path::new(""), Path::new("."), &file, &missing] {
            assert!(offline(path, None).is_err());
        }
        assert!(!missing.exists());

        // 只有未配置根目录的仓库内运行可以按需创建默认目录。
        let default = scratch.join("tmp/xgc-s5");
        let created = resolve(None, None, || default.clone()).unwrap();
        assert_eq!(created, default.canonicalize().unwrap());
    }
}
