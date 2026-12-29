//! 用独立进程隔离用户目录。任何一次失败也不能碰测试机上的真实存档。
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use xgc_editor::EditorState;
use xgc_store::ProjectSession;
use xgc_world::{Script, Transform, World};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root = env::temp_dir().join(format!(
            "xgc-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(root: &Path) {
    fs::create_dir_all(root).unwrap();
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        Script {
            paths: vec!["Scripts/slot.lua".into()],
        },
    ));
    ProjectSession::create(root, "入口", &world, &[]).unwrap();
    fs::write(
        root.join("Scripts/slot.lua"),
        r#"
    local frame=0
    function update(ctx)
        frame=frame+1
        if frame==1 then
            if has_save(ctx,"checkpoint") then
                assert(save_slots(ctx)[1]=="checkpoint")
                load_game(ctx,"checkpoint")
            else
                assert(#save_slots(ctx)==0)
                set_pos(ctx,7,0,0)
                save_set(ctx,"chapter",42)
                save_game(ctx,"checkpoint")
            end
        else
            assert(save_get(ctx,"chapter")==42 and pos(ctx).x==7)
        end
    end"#,
    )
    .unwrap();
}

fn isolated(cmd: &mut Command, home: &Path) -> String {
    let Output {
        status,
        stdout,
        stderr,
    } = cmd
        .env("LOCALAPPDATA", home)
        .env("XDG_DATA_HOME", home)
        .env("HOME", home)
        .output()
        .unwrap();
    let message = format!(
        "{}\n{}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );
    assert!(status.success(), "{status} {message}");
    message
}

fn preview(root: &Path, home: &Path) {
    isolated(
        Command::new(env::current_exe().unwrap())
            .args(["--exact", "preview_uses_a_private_profile"])
            .env("XGC_PROFILE_CHILD", root),
        home,
    );
}

fn slot(home: &Path, scope: &str) -> PathBuf {
    let dir = home.join("XGC").join(scope);
    let dirs = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .collect::<Vec<_>>();
    assert_eq!(dirs.len(), 1);
    dirs[0]
        .as_ref()
        .unwrap()
        .path()
        .join("Saves/checkpoint.sav")
}

#[test]
fn preview_uses_a_private_profile() {
    if let Some(file) = env::var_os("XGC_PROFILE_CHILD") {
        let mut editor = EditorState::open(PathBuf::from(file)).unwrap();
        editor.play(Default::default()).unwrap();
        editor.pause();
        for _ in 0..2 {
            editor.step().unwrap();
        }
        editor.stop();
        assert!(!editor.is_dirty());
        return;
    }
    let temp = Temp::new();
    let root = temp.0.join("示例");
    let home = temp.0.join("用户");
    project(&root);
    preview(&root, &home);
    assert!(!root.join("Saves").exists(), "Play 在工程内创建了存档");
    let save = slot(&home, "Preview");
    let before = fs::read(&save).unwrap();
    preview(&root, &home);
    assert_eq!(fs::read(save).unwrap(), before);
    assert!(!home.join("XGC/Player").exists());
}

#[test]
fn preview_leaves_install_relative_slots_alone() {
    let temp = Temp::new();
    let root = temp.0.join("工程");
    let home = temp.0.join("用户");
    project(&root);
    fs::create_dir(root.join("Saves")).unwrap();
    let misplaced = root.join("Saves/checkpoint.sav");
    fs::write(&misplaced, b"unrelated").unwrap();
    preview(&root, &home);
    assert!(slot(&home, "Preview").is_file());
    assert_eq!(fs::read(misplaced).unwrap(), b"unrelated");
}

#[test]
fn independent_projects_and_save_as_receive_distinct_identities() {
    let temp = Temp::new();
    let a = temp.0.join("A/同名");
    let b = temp.0.join("B/同名");
    let c = temp.0.join("C/同名");
    project(&a);
    project(&b);
    fs::create_dir_all(c.parent().unwrap()).unwrap();
    EditorState::open(&a).unwrap().save_project_as(&c).unwrap();
    let manifest = |p: &Path| xgc_store::load_project(&p.join("project.xgc")).unwrap();
    let home = temp.0.join("用户");
    let mut ids = std::collections::HashSet::new();
    for path in [&a, &b, &c] {
        let id = manifest(path).game_id;
        assert!(
            ids.insert(id.clone()),
            "新建和另存不能沿用另一款游戏的用户数据身份"
        );
        preview(path, &home);
        assert!(home
            .join("XGC/Preview")
            .join(id.as_str())
            .join("Saves/checkpoint.sav")
            .is_file());
    }
    let original = manifest(&a);
    let mut changed = original.clone();
    changed.game_id = manifest(&b).game_id;
    assert!(xgc_store::save_project(&a.join("project.xgc"), &changed).is_err());
    assert_eq!(manifest(&a), original);
}

#[test]
#[ignore = "需要同次构建的 XGC_CLI_EXE 和 XGC_PLAYER_EXE"]
fn native_pack_update_rollback_and_play_do_not_share_install_files() {
    let temp = Temp::new();
    let root = temp.0.join("源");
    let home = temp.0.join("用户");
    let pkg = temp.0.join("发布");
    let old = temp.0.join("旧版");
    project(&root);
    let pack = || {
        isolated(
            Command::new(env::var_os("XGC_CLI_EXE").unwrap())
                .arg("pack")
                .arg(&root)
                .arg(&pkg),
            &home,
        )
    };
    let player = |path: &Path| {
        isolated(
            Command::new(env::var_os("XGC_PLAYER_EXE").unwrap())
                .arg(path)
                .arg("2"),
            &home,
        )
    };
    pack();
    assert!(player(&pkg).contains("已存档"));
    assert!(!pkg.join("Saves").exists(), "播放器写入了游戏包");
    let save = slot(&home, "Player");
    let before = fs::read(&save).unwrap();
    fs::rename(&pkg, &old).unwrap();
    assert!(player(&old).contains("已读档"));
    let script = root.join("Scripts/slot.lua");
    fs::write(
        &script,
        format!("-- 更新\n{}", fs::read_to_string(&script).unwrap()),
    )
    .unwrap();
    pack();
    assert!(player(&pkg).contains("已读档"));
    assert!(player(&old).contains("已读档"));
    assert!(player(&root).contains("已读档"));
    preview(&root, &home);
    assert!(slot(&home, "Preview").is_file());
    let automated = || {
        isolated(
            Command::new(env::var_os("XGC_CLI_EXE").unwrap())
                .arg("run-cooked")
                .arg(&pkg)
                .arg("2"),
            &home,
        )
    };
    assert!(automated().contains("已存档"));
    assert!(slot(&home, "Automation").is_file());
    assert!(automated().contains("已读档"));
    assert_eq!(fs::read(save).unwrap(), before);
    for dir in [root, pkg, old] {
        assert!(!dir.join("Saves").exists());
    }
}
