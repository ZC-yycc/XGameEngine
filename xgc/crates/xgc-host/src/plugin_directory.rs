//! Windows 原生模块在整个进程内驻留。仅含原生插件的单文件游戏需要临时目录。
//! 由同一程序的子进程创建目录，主进程退出导致管道关闭后删除。参数不接受清理路径。
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WORKER: &str = "--xgc-native-workspace";
static ENABLED: AtomicBool = AtomicBool::new(false);

/// 仅支持这一内部入口的宿主可以为单文件包创建原生插件工作目录。
pub fn plugin_workspace_entry() -> Option<ExitCode> {
    if std::env::args_os().nth(1).is_some_and(|arg| arg == WORKER) {
        return Some(match serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        });
    }
    ENABLED.store(true, Ordering::Relaxed);
    None
}

fn serve() -> io::Result<()> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let name = format!("xgc-plugin-{}-{}", std::process::id(), time.as_nanos());
    let path = std::env::temp_dir().join(&name);
    fs::create_dir(&path)?;
    let wait = || -> io::Result<()> {
        let mut out = io::stdout().lock();
        writeln!(out, "{name}")?;
        out.flush()?;
        io::copy(&mut io::stdin().lock(), &mut io::sink())?;
        Ok(())
    };
    let result = wait();
    // 系统释放管道和映射的先后不确定。只清理本进程新建的目录。
    for _ in 0..100 {
        match fs::remove_dir_all(&path) {
            Ok(()) => return result,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(e) => return Err(e),
        }
    }
    fs::remove_dir_all(path)?;
    result
}

fn start() -> io::Result<(PathBuf, Child)> {
    let mut cmd = Command::new(std::env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .arg(WORKER)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut name = String::new();
    io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut name)?;
    let name = name.trim_end();
    if !name.starts_with("xgc-plugin-") || name.contains(['/', '\\', ':']) {
        return Err(io::Error::other("无法创建原生插件临时目录"));
    }
    Ok((std::env::temp_dir().join(name), child))
}

pub(crate) fn create() -> Result<PathBuf, String> {
    // 静态句柄使管道和 DLL 同寿命。关闭窗口、复验和异常退出都由系统关闭写端。
    static OWNER: OnceLock<Result<(PathBuf, Child), String>> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if !cfg!(windows) || !ENABLED.load(Ordering::Relaxed) {
        return Err("当前宿主不支持游戏包中的原生插件".into());
    }
    let (root, _) = OWNER
        .get_or_init(|| start().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(Clone::clone)?;
    let path = root.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
    fs::create_dir(&path).map_err(|e| e.to_string())?;
    Ok(path)
}
