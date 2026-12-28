use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value as Json};
use xgc_store::save_world;
use xgc_world::{Script, Transform, World};

use super::{request, tool, tool_result, vec3, Scratch};

const MANIFEST: &str = r#"(
    format_version: 5, game_id: "ab1234567890abcdeffedcba09876543",
    next_entity_id: 100,
    name: "Agent scene preview",
    scene_catalog: (
        entry_scene: "  Levels\\Workshop.json  ",
        build_order: ["Levels/Workshop.json", "Levels/Annex.json", "Levels/Roof.json"],
        files: [
            (scene: "Levels/Roof.json", world: "maps/tower.json"),
            (scene: "Levels/Workshop.json", world: "maps/entry.json"),
            (scene: "Levels/Annex.json", world: "maps/bridge.json"),
        ],
    ),
    content: (models: "Models", textures: "Textures", audio: "Audio",
              prefabs: "Prefabs", scripts: "Scripts"),
)"#;

const WORKSHOP: &str = r#"
    local here = [[  Levels\Workshop.json  ]]
    function update(ctx)
        if scene_count(ctx) == 0 then
            assert(current_scene(ctx) == "" and scene_index(ctx) == nil)
            set_pos(ctx, pos(ctx).x + 2, 0, 0)
            return
        end
        assert(scene_count(ctx) == 3 and scene_index(ctx) == 0)
        assert(current_scene(ctx) == here)
        assert(pos(ctx).x == 10 or pos(ctx).x == 41)
        load_scene_at(ctx, 2)
        load_scene(ctx, [[  Levels\Annex.json  ]])
        assert(current_scene(ctx) == here)
    end
"#;

const ANNEX: &str = r#"
    function start(ctx)
        assert(pos(ctx).x == 20, "replay continued after the first changed checkpoint")
        assert(current_scene(ctx) == [[  Levels\Annex.json  ]] and scene_index(ctx) == 1)
        load_scene_at(ctx, 2)
    end
"#;

const ROOF: &str = r#"
    function start(ctx)
        assert(current_scene(ctx) == 'Levels/Roof.json' and scene_index(ctx) == 2)
        assert(ui_spawn_panel(ctx, 0, 0, 4, 4) ~= 0)
        set_pos(ctx, delta(ctx) == 0.25 and 33 or 34, 0, 0)
    end
"#;

fn write_world(path: &Path, id: u64, x: f32, script: &str) {
    let mut world = World::new();
    world.reserve_entity_ids(id);
    let key = world.spawn((
        Transform {
            position: [x, 0.0, 0.0],
            ..Transform::default()
        },
        Script {
            paths: vec![format!("Scripts/{script}.lua")],
        },
    ));
    assert_eq!(world.entity(key).unwrap().raw(), id);
    save_world(path, &world.world_data()).unwrap();
}

fn preview_result(frames: u32) -> Json {
    let watch: Vec<_> = [11, 22, 33, 100]
        .into_iter()
        .map(|id| json!({"id": id.to_string(), "path": "core.transform:position"}))
        .collect();
    json!({"frames": frames, "watch": watch})
}

#[test]
fn paired_scene_preview_matches_native_trace_and_replays_from_its_own_origin() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let manifest = root.join("project.xgc");
    let other_manifest = root.join("assets-only.xgc");
    fs::write(&manifest, MANIFEST).unwrap();
    // 同目录、同世界与同内容，只有实际清单身份不同。
    fs::write(&other_manifest, MANIFEST).unwrap();
    fs::create_dir(root.join("Scripts")).unwrap();
    fs::create_dir(root.join("maps")).unwrap();
    for (name, script) in [("workshop", WORKSHOP), ("annex", ANNEX), ("roof", ROOF)] {
        fs::write(root.join(format!("Scripts/{name}.lua")), script).unwrap();
    }
    let a = root.join("maps/entry.json");
    let b = root.join("maps/bridge.json");
    let c = root.join("maps/tower.json");
    write_world(&a, 11, 10.0, "workshop");
    write_world(&b, 22, 20.0, "annex");
    write_world(&c, 33, 30.0, "roof");
    let a_bytes = fs::read(&a).unwrap();
    let b_bytes = fs::read(&b).unwrap();
    let c_bytes = fs::read(&c).unwrap();

    let native = Command::new(env!("CARGO_BIN_EXE_xgc"))
        .arg("trace")
        .arg(&a)
        .arg("3")
        .arg(root)
        .output()
        .unwrap();
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    let stdout = String::from_utf8(native.stdout).unwrap();
    let native_hashes: Vec<_> = stdout
        .lines()
        .filter(|line| line.starts_with("frame="))
        .map(|line| line.rsplit_once("hash=").unwrap().1)
        .collect();
    assert_eq!(native_hashes.len(), 4, "{stdout}");

    let mut child = Command::new(env!("CARGO_BIN_EXE_xgc"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut call = |req: Json| -> Json {
        writeln!(stdin, "{req}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        assert_ne!(stdout.read_line(&mut line).unwrap(), 0);
        let res: Json = serde_json::from_str(&line).unwrap();
        assert_eq!(res["id"], req["id"], "{res}");
        res
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let init = call(request(
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18"}),
        ));
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        let mut next_id = 2;
        let mut run = |name, params| {
            let result = tool_result(&call(tool(next_id, name, params)));
            next_id += 1;
            result
        };

        let load = run("world_load", json!({"path": a}));
        assert_eq!(load["next_entity_id"], "100");
        let before = run("world_snapshot", json!({}));
        let mut args = preview_result(3);
        args["project"] = json!(root);
        let paired = run("sim_run", args);
        assert_eq!(paired["frames_run"], 3);
        for (i, hash) in native_hashes.iter().enumerate() {
            assert_eq!(
                paired["checkpoints"][i],
                json!({"frame": i, "state_hash": hash})
            );
        }
        assert_eq!(paired["state_hash"], native_hashes[3]);
        assert_eq!(
            paired["watch"][0]["values"],
            json!([vec3(10.0), null, null, null])
        );
        assert_eq!(
            paired["watch"][1]["values"],
            json!([null, vec3(20.0), null, null])
        );
        assert_eq!(
            paired["watch"][2]["values"],
            json!([null, null, vec3(30.0), vec3(34.0)])
        );
        assert_eq!(
            paired["watch"][3]["values"],
            json!([null, null, null, vec3(0.0)])
        );
        let plain = run("sim_run", preview_result(1));
        assert_eq!(plain["watch"][0]["values"], json!([vec3(10.0), vec3(10.0)]));
        let mut assets = preview_result(1);
        assets["project"] = json!(other_manifest);
        let foreign = run("sim_run", assets);
        assert_eq!(
            foreign["watch"][0]["values"],
            json!([vec3(10.0), vec3(12.0)])
        );
        assert_eq!(run("world_snapshot", json!({})), before);

        let planned = run(
            "edit_plan",
            json!({"commands": [{"SetField": {
                "entity": "11", "component": 257, "field": "position", "value": vec3(41.0)
            }}]}),
        );
        assert_eq!(planned["valid"], true);
        run("edit_apply", json!({"plan_id": planned["plan_id"]}));
        let unsaved = run("world_snapshot", json!({}));
        let mut args = preview_result(3);
        args["project"] = json!(root.join("maps/../project.xgc"));
        args["dt"] = json!(0.25);
        args["record"] = json!(true);
        let recorded = run("sim_run", args);
        assert_eq!(recorded["watch"][0]["values"][0], vec3(41.0));
        assert_eq!(recorded["watch"][2]["values"][3], vec3(33.0));
        assert_eq!(recorded["watch"][3]["values"][3], vec3(0.0));
        assert_eq!(run("world_snapshot", json!({})), unsaved);
        assert_eq!(fs::read(&a).unwrap(), a_bytes);
        assert_eq!(fs::read(&b).unwrap(), b_bytes);
        assert_eq!(fs::read(&c).unwrap(), c_bytes);
        assert_eq!(fs::read_to_string(&manifest).unwrap(), MANIFEST);

        let trace_id = &recorded["trace_id"];
        run("edit_undo", json!({}));
        run("world_load", json!({"path": c}));
        let next_scene = run("world_snapshot", json!({}));
        // 作者另行领号不会改变已经记录的运行时 ID 水位。
        fs::write(
            &manifest,
            MANIFEST.replace("next_entity_id: 100", "next_entity_id: 105"),
        )
        .unwrap();
        let matched = run("sim_replay", json!({"trace_id": trace_id}));
        assert_eq!(
            matched,
            json!({"trace_id": trace_id, "matched": true,
                                  "frames_run": 3, "first_divergence": null})
        );
        assert_eq!(run("world_snapshot", json!({})), next_scene);

        run("world_restore", json!({"data": unsaved["data"]}));
        let mut assets = preview_result(1);
        assets["project"] = json!(manifest);
        let detached = run("sim_run", assets);
        assert_eq!(
            detached["watch"][0]["values"],
            json!([vec3(41.0), vec3(43.0)])
        );
        assert_eq!(run("sim_replay", json!({"trace_id": trace_id})), matched);

        write_world(&b, 22, 26.0, "annex");
        let changed = run("sim_replay", json!({"trace_id": trace_id}));
        assert_eq!(changed["matched"], false);
        assert_eq!(changed["frames_run"], 1);
        let split = &changed["first_divergence"];
        assert_eq!(split["frame"], 1);
        assert_eq!(
            split["expected_hash"],
            recorded["checkpoints"][1]["state_hash"]
        );
        assert_ne!(split["actual_hash"], split["expected_hash"]);
        assert_eq!(
            split["watch"],
            json!([{"id": "22", "path": "core.transform:position",
                                          "expected": vec3(20.0), "actual": vec3(26.0)}])
        );
        assert_eq!(run("world_snapshot", json!({})), unsaved);
    }));
    // Windows 上即使断言失败也先收掉子进程，免得锁住测试二进制。
    drop(stdin);
    drop(stdout);
    let output = child.wait_with_output().unwrap();
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
