//! 独立游戏模板。只打开程序旁的同名 .xgpak，既不搜索工作目录，也不接受外部项目参数。
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("独立玩家导出当前仅支持 Windows");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    if let Some(code) = xgc_host::plugin_workspace_entry() {
        return code;
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (verify, licenses) = match args.as_slice() {
        [] => (false, false),
        [flag] if flag == "--verify" => (true, false),
        [flag] if flag == "--licenses" => (false, true),
        _ => return std::process::ExitCode::from(2),
    };
    if let Err(error) = windows::run(verify, licenses) {
        eprintln!("{error}");
        if !verify && !licenses {
            windows::startup_failure();
        }
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::System::LibraryLoader::{
        FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource,
    };
    use xgc_asset::game::{Archive, GameLaunch};
    use xgc_player::{Launch, NativePluginTrust};
    use xgc_store::NativePluginGrant;

    fn resource(kind: u16) -> Result<&'static [u8], String> {
        // SAFETY: 只读当前进程主模块中编号为 1 的资源，整数资源 ID 采用 MAKEINTRESOURCEW
        // 的表示。模块在整个进程内有效，长度由同一资源句柄给出，空指针不构造切片。
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let resource = FindResourceW(
                module,
                std::ptr::without_provenance(1),
                std::ptr::without_provenance(kind as usize),
            );
            if !resource.is_null() {
                let size = SizeofResource(module, resource);
                let data = LockResource(LoadResource(module, resource));
                if !data.is_null() && size != 0 && size <= 4 * 1024 * 1024 {
                    return Ok(std::slice::from_raw_parts(data.cast(), size as usize));
                }
            }
        }
        Err("启动程序缺少导出资源".into())
    }

    pub fn run(verify: bool, licenses: bool) -> Result<(), String> {
        let app: GameLaunch = serde_json::from_slice(resource(10)?).map_err(|e| e.to_string())?;
        let icon = if app.icon {
            let mut reader = png::Decoder::new(resource(3)?)
                .read_info()
                .map_err(|e| e.to_string())?;
            let mut pixels = vec![0; reader.output_buffer_size()];
            let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
            Some(
                winit::window::Icon::from_rgba(pixels, info.width, info.height)
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let root = exe.with_extension("xgpak");
        if licenses {
            let archive = Archive::open(&root, Some(&app))?;
            print!("{}", archive.notices());
            return Ok(());
        }
        let launch = Launch::game(&root, &app)?;
        let grants = app
            .grants
            .iter()
            .map(|g| g.parse::<NativePluginGrant>().map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        // SAFETY: 与启动程序同一信任边界内的资源，只含构建者在命令行明确提供的授权。
        // 不从包、交付清单、工作目录、参数或环境读取许可。
        let trust = unsafe { NativePluginTrust::from_explicit_grants(&grants) };
        if verify {
            let stats = xgc_player::verify_game(launch, trust)?;
            println!("verified {} {:016x}", app.package, stats.state_hash);
            Ok(())
        } else {
            xgc_player::window::run_game(launch, trust, &app, icon).map_err(|err| err.to_string())
        }
    }

    pub fn startup_failure() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
        // 可能尚无可验证的游戏身份，不能据此查玩家语言偏好。
        let text: Vec<u16> = [
            "无法启动游戏，请检查游戏文件是否完整。",
            "無法啟動遊戲，請檢查遊戲檔案是否完整。",
            "Cannot start the game. Check the game files.",
            "ゲームを起動できません。ファイルを確認してください。",
            "게임을 시작할 수 없습니다. 게임 파일을 확인하세요.",
            "Не удалось запустить игру. Проверьте файлы игры.",
        ]
        .join("\n")
        .encode_utf16()
        .chain([0])
        .collect();
        // SAFETY: 同步调用，两个 UTF-16 字符串均带终止符且在返回前有效。
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                windows_sys::w!("XGC"),
                MB_ICONERROR,
            );
        }
    }
}
