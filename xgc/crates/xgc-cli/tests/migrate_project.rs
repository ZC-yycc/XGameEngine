//! 真实项目迁移的 Lua 审计必须与 dry-run 共用口径，且不改脚本原文。

use std::fs;
use std::path::Path;
use std::process::Command;

#[cfg(windows)]
#[path = "support/behaviors_map.rs"]
mod behaviors_map;

#[cfg(windows)]
fn migrate(source: &Path, target: &Path, map: &Path, dry_run: bool) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgc"));
    command
        .arg("migrate")
        .args([source, target])
        .arg("--plugin-map")
        .arg(map);
    if dry_run {
        command.arg("--dry-run");
    }
    let output = command.output().unwrap();
    let (status, stdout, stderr) = (output.status, output.stdout, output.stderr);
    assert!(
        status.success(),
        "{status}: {}",
        String::from_utf8_lossy(&stderr)
    );
    assert!(stderr.is_empty(), "{}", String::from_utf8_lossy(&stderr));
    String::from_utf8(stdout).unwrap()
}

#[cfg(windows)]
fn lua_report(report: &str) -> &str {
    let (summary, audit) = report.split_once("\n  lua-api: ").expect(report);
    assert!(
        summary.starts_with("migrate: project=XGame scenes=4 entities=35 "),
        "{summary}"
    );
    assert_eq!(
        summary.lines().nth(1).unwrap(),
        "  entity ID map: entity-id-map.json"
    );
    audit
}

fn scratch(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "xgc-cli-migration-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ))
}

#[test]
fn real_xgame_without_mapping_reports_both_located_attachments() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let scratch = scratch("missing-map");
    let target = scratch.join("project");
    for dry_run in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xgc"));
        cmd.arg("migrate").args([&source, &target]);
        if dry_run {
            cmd.arg("--dry-run");
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let error = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            error.matches("[MIGRATE.PLUGIN_MAPPING_MISSING]").count(),
            2,
            "{error}"
        );
        assert!(
            error.contains("Scenes/components.ron 实体 2 附件 3 Rust \"Spinner\""),
            "{error}"
        );
        assert!(
            error.contains("Scenes/components.ron 实体 3 附件 3 Rust \"Bobber\""),
            "{error}"
        );
        assert!(!scratch.exists());
    }
}

#[cfg(windows)]
#[test]
fn project_migration_reports_installed_lua_api_and_settlement() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let scratch = scratch("lua");
    let map = behaviors_map::prepare(&scratch.join("bundle"));
    let target = scratch.join("project");
    let script = "Scripts/Jumper.lua";
    let original = fs::read(source.join(script)).unwrap();
    let dry_run = migrate(&source, &target, &map, true);
    assert!(!target.exists(), "dry-run 不应创建输出目录");
    let audit = lua_report(&dry_run);
    assert_eq!(dry_run, migrate(&source, &target, &map, true));
    let migrated = migrate(&source, &target, &map, false);
    assert_eq!(audit, lua_report(&migrated));
    assert_eq!(fs::read(target.join(script)).unwrap(), original);
    assert_eq!(fs::read(source.join(script)).unwrap(), original);
    fs::remove_dir_all(scratch).unwrap();

    assert!(
        audit.starts_with("legacy=182 registered=182 missing=0 standard_only=0 extra=0\n"),
        "{audit}"
    );
    for evidence in [
        "[time] registered=[delta,error,log,set_time_scale,time,time_scale,warn] absent=[]",
        "[animation] registered=[morph,set_anim_additive_clip,set_anim_additive_weight,set_anim_clip,set_anim_fade_time,set_anim_looping,set_anim_param,set_anim_speed,set_morph] absent=[]",
        "[state] registered=[state_clear,state_get,state_get_or,state_has,state_remove,state_set] absent=[]",
        "xgc=[add,log,remove,set]",
        "[entity] registered=[destroy,distance_to,entity_at,entity_count,entity_forward,entity_id,entity_model,entity_name,entity_pos,entity_rot,entity_scale,set_entity_model,set_entity_pos,set_entity_rot,set_entity_scale,set_parent] absent=[]",
        "[transform] registered=[forward,local_pos,pos,right,rot,rotate,scale,self_id,self_name,set_local_pos,set_pos,set_rot,set_scale,translate,up] absent=[]",
        "registered=[action_down,action_pressed,action_released,axis,key_down,key_pressed,mouse_delta,mouse_down,mouse_pos,mouse_pressed,pad_axis,pad_button_down,pad_connected,scroll,touch,touch_count]",
        "[input] registered=[action_down,action_pressed,action_released,axis,key_down,key_pressed,mouse_delta,mouse_down,mouse_pos,mouse_pressed,pad_axis,pad_button_down,pad_connected,scroll,touch,touch_count] absent=[]",
        "[camera] registered=[active_camera,camera_fov,look_at,look_at_entity,set_active_camera,set_camera_fov] absent=[]",
        "[math] registered=[clamp,deg_to_rad,lerpf,rad_to_deg,vadd,vcross,vdistance_to,vdot,vec2,vec3,vlength,vlength_squared,vlerp,vmul,vnormalized,vsub,vtostring] absent=[]",
        "[spawn] registered=[spawn_ball,spawn_entity,spawn_entity_at,spawn_prefab,spawn_prefab_under,spawn_static_box] absent=[]",
        "timing [hooks]",
        "timing [physics]",
        "timing [collision]",
        "timing [spawn]",
        "timing [transform]",
        "局部 YXZ 欧拉角",
        "timing [animation]",
        "[scene] registered=[current_scene,load_scene,load_scene_at,scene_count,scene_index] absent=[]",
        "timing [scene]",
        "新场景在下一固定步开始执行脚本",
    ] {
        assert!(audit.contains(evidence), "缺少 {evidence}：{audit}");
    }
}
