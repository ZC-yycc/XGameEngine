//! XGC 命令行 M1：schema / check / bench / export / import。

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use xgc_asset::scan as scan_assets;
use xgc_reflect::Registry;
use xgc_script::LuaHost;
use xgc_sim::{play, write_wav_mono, AudioLibrary, Scenario, SoftwareMixer};
use xgc_store::{load_world, save_snapshot};
use xgc_world::{Name, Transform, Velocity, World};

mod agent_cmd;
mod assets_cmd;
mod audio;
mod check_cmd;
mod clips_cmd;
mod compare_cmd;
mod cook_cmd;
#[cfg(windows)]
mod export_game;
mod gate_cmd;
mod input_cmd;
mod parity_cmd;
mod plan_cmd;
mod render;
mod runtime_cmd;
mod script_cmd;
mod trace_cmd;
mod world_cmd;

fn main() -> ExitCode {
    if let Some(code) = xgc_host::plugin_workspace_entry() {
        return code;
    }
    let mut args = std::env::args().skip(1);
    let command = args.next();
    match command.as_deref() {
        Some("schema") => schema(),
        Some("check") => check_cmd::check(
            args.next().as_deref(),
            args.next().as_deref() == Some("--editor-report"),
        ),
        Some("bench") => bench(),
        Some("plan") => plan_cmd::plan(),
        Some("export") => export(args.next().as_deref()),
        #[cfg(windows)]
        Some("export-game") => export_game::run(args),
        Some("import") => import(args.next().as_deref()),
        Some("run") => run(args.next().as_deref()),
        Some("trace") => trace_cmd::trace(
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
        ),
        Some("gate") => {
            let mut world = None;
            let mut assets = None;
            let mut references = None;
            let mut total = None;
            let mut structural = None;
            let mut strict_total = false;
            let mut position = 0usize;
            for arg in args {
                if arg == "--strict-total" {
                    strict_total = true;
                    continue;
                }
                match position {
                    0 => world = Some(arg),
                    1 => assets = Some(arg),
                    2 => references = Some(arg),
                    3 => total = Some(arg),
                    4 => structural = Some(arg),
                    _ => {}
                }
                position += 1;
            }
            gate_cmd::gate(
                world.as_deref(),
                assets.as_deref(),
                references.as_deref(),
                total.as_deref(),
                structural.as_deref(),
                strict_total,
            )
        }
        Some("gpu-env") => gate_cmd::write_env(args.next().as_deref()),
        Some("run-world") => world_cmd::run_world(
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
        ),
        Some("run-scripts") => runtime_cmd::run_scripts(
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
        ),
        Some(command @ ("serve" | "mcp")) => agent_cmd::serve(command, args),
        Some("render-graph") => render::render_graph(),
        Some("gpu-probe") => render::gpu_probe(),
        Some("mesh-probe") => render::mesh_probe(args.next().as_deref()),
        Some("skeleton") => skeleton_glb(args.next().as_deref()),
        Some("assets") => assets_cmd::assets(args.next().as_deref()),
        Some("image-diff") => compare_cmd::image(
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
        ),
        Some("parity") => parity_cmd::parity(
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
        ),
        Some(command @ ("cook" | "pack" | "apply-delta" | "recover-package")) => {
            cook_cmd::delivery::run(command, args)
        }
        Some(command @ ("publisher-keygen" | "sign-package" | "verify-package")) => {
            cook_cmd::publisher::run(command, args)
        }
        Some("run-cooked") => cook_cmd::run_cooked(args),
        Some("clips") => clips_cmd::clips(args.next().as_deref()),
        Some("audio") => audio(args.next().as_deref()),
        Some("mix") => mix(args.next().as_deref(), args.next().as_deref()),
        Some("play") => audio::play_wav(args.next().as_deref()),
        Some("input") => input_cmd::inspect(args.next().as_deref()),
        Some("lua") => lua(args.next().as_deref()),
        Some("script-check") => script_cmd::check(args.next().as_deref()),
        Some("render-frame") => render::render_frame(
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
            args.next().as_deref(),
        ),
        other => {
            if let Some(command) = other {
                eprintln!("未知命令：{command}");
            }
            eprintln!(
                "用法：xgc <schema|check [路径]|script-check <脚本.lua>|bench|plan|serve|mcp|export <路径>|export-game <项目> [输出目录] [--publisher-key <私钥>] [--trust-native-plugin <摘要对>]…|import <路径>|run [帧数]|image-diff <参考图> <待测图> [阈值] [report]|cook <项目根> <输出目录> [--delta-from <基包 cook.json>]|pack [世界.json] <项目根> <输出目录> [--delta-from <基包 cook.json>]|apply-delta <基包目录> <增量目录> <输出包目录> [--publisher <公钥hex> <签名文件>]|recover-package <输出包目录> [--publisher <公钥hex> <签名文件>]|publisher-keygen <新私钥文件>|sign-package <包目录> <私钥文件> <新签名文件>|verify-package <包目录> --publisher <公钥hex> <签名文件>|verify-package <游戏.xgpak> --publisher <公钥hex>|run-cooked <包目录> [帧数] [--scene 场景] [--publisher <公钥hex> <签名文件>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…|render-graph|gpu-probe|mesh-probe <路径>|assets <项目根>|render-frame <世界.json> <out.ppm> [资产根] [宽] [高] [帧数]|run-world <世界.json> [帧数] [线程数]|trace <世界.json> [帧数] [资产根] [线程数]|gate <世界.json> <资产根> <参考目录> [总差异%] [结构性%] [--strict-total]|gpu-env [参考目录]|parity <参考图> <待测图> [结构性%] [内部%]>"
            );
            ExitCode::from(2)
        }
    }
}

fn builtin_registry() -> Result<Registry, String> {
    Ok(xgc_world::builtin_registry())
}

fn schema() -> ExitCode {
    let registry = match builtin_registry() {
        Ok(registry) => registry,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(1);
        }
    };

    match serde_json::to_string_pretty(&registry.schema()) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("schema 序列化失败：{err}");
            ExitCode::from(1)
        }
    }
}

fn demo_world() -> World {
    let mut world = World::new();
    for i in 0..3 {
        world.spawn((
            Transform {
                position: [i as f32, 0.0, 0.0],
                ..Transform::default()
            },
            Name {
                value: format!("demo_{i}"),
            },
        ));
    }
    world
}

fn export(path: Option<&str>) -> ExitCode {
    let Some(path) = path else {
        eprintln!("用法：xgc export <路径>");
        return ExitCode::from(2);
    };
    let world = demo_world();
    let data = world.world_data();
    match save_snapshot(Path::new(path), &data) {
        Ok(()) => {
            println!(
                "export: {} 个实体，revision {} -> {path}",
                data.entities.len(),
                data.revision
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("导出失败：{err}");
            ExitCode::from(1)
        }
    }
}

fn import(path: Option<&str>) -> ExitCode {
    let Some(path) = path else {
        eprintln!("用法：xgc import <路径>");
        return ExitCode::from(2);
    };
    let data = match load_world(Path::new(path)) {
        Ok(data) => data,
        Err(err) => {
            eprintln!("读取失败：{err}");
            return ExitCode::from(1);
        }
    };
    let mut world = World::new();
    if let Err(message) = world.restore_world_data(&data) {
        eprintln!("恢复失败：{message}");
        return ExitCode::from(1);
    }
    println!(
        "import: {} 个实体，revision {}，hash {:016x}",
        world.len(),
        world.revision(),
        world.state_hash()
    );
    ExitCode::SUCCESS
}

fn lua(path: Option<&str>) -> ExitCode {
    let Some(path) = path else {
        eprintln!("用法：xgc lua <脚本.lua>");
        return ExitCode::from(2);
    };
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(err) => {
            eprintln!("读取脚本失败：{err}");
            return ExitCode::from(2);
        }
    };
    let host = match LuaHost::new() {
        Ok(host) => host,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    match host.run(path, &source) {
        Ok(()) => {
            println!("lua: {path} 执行完成");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(2)
        }
    }
}

fn skeleton_glb(path: Option<&str>) -> ExitCode {
    let Some(path) = path else {
        eprintln!("用法：xgc skeleton <模型.glb>");
        return ExitCode::from(2);
    };
    match xgc_render::load_glb_skeleton(Path::new(path)) {
        Ok(graph) => {
            println!("skeleton: {} joints", graph.joints.len());
            for (index, joint) in graph.joints.iter().enumerate() {
                match joint.parent {
                    Some(parent) => println!("{index} {} parent={parent}", joint.name),
                    None => println!("{index} {} parent=-", joint.name),
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("骨骼读取失败：{err}");
            ExitCode::from(2)
        }
    }
}

fn mix(input: Option<&str>, output: Option<&str>) -> ExitCode {
    let (Some(input), Some(output)) = (input, output) else {
        eprintln!("用法：xgc mix <输入.wav> <输出.wav>");
        return ExitCode::from(2);
    };
    let clip = match xgc_sim::load_wav(Path::new(input)) {
        Ok(clip) => clip,
        Err(err) => {
            eprintln!("加载音频失败：{err}");
            return ExitCode::from(2);
        }
    };
    let frames = clip.frames();
    let rate = clip.sample_rate;
    let mut mixer = SoftwareMixer::new(rate);
    mixer.play(std::sync::Arc::new(clip), xgc_world::PlaySound::new(input));
    let samples = mixer.mix(frames);
    if let Err(err) = write_wav_mono(Path::new(output), rate, &samples) {
        eprintln!("写出混音失败：{err}");
        return ExitCode::from(2);
    }
    let peak = samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    println!(
        "mix: {} 帧 @ {} Hz -> {}，peak={:.3}",
        samples.len(),
        rate,
        output,
        peak
    );
    ExitCode::SUCCESS
}

fn audio(dir: Option<&str>) -> ExitCode {
    let Some(dir) = dir else {
        eprintln!("用法：xgc audio <WAV 目录>");
        return ExitCode::from(2);
    };
    match AudioLibrary::load_dir(Path::new(dir)) {
        Ok((library, issues)) => {
            for name in library.names() {
                if let Some(clip) = library.get(name) {
                    println!(
                        "audio: {name} {:.3}s {} Hz {}ch peak={:.3}",
                        clip.duration(),
                        clip.sample_rate,
                        clip.channels,
                        clip.peak()
                    );
                }
            }
            for issue in &issues {
                eprintln!("audio: {issue}");
            }
            println!("audio: {} 个素材，{} 条问题", library.len(), issues.len());
            if issues.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(err) => {
            eprintln!("加载音频失败：{err}");
            ExitCode::from(2)
        }
    }
}

fn run(frames: Option<&str>) -> ExitCode {
    let frames: u64 = match frames {
        Some(text) => match text.parse() {
            Ok(frames) => frames,
            Err(_) => {
                eprintln!("帧数不是整数：{text}");
                return ExitCode::from(2);
            }
        },
        None => 60,
    };
    let world = demo_world();
    let scenario = Scenario {
        initial: world.world_data(),
        frames,
        fixed_dt: 1.0 / 60.0,
        commands: Vec::new(),
    };
    match play(&scenario) {
        Ok((_world, trace)) => {
            if let Some(last) = trace.frames.last() {
                println!(
                    "run: frames={frames} entities={} revision={} hash={:016x}",
                    last.entities, last.revision, last.state_hash
                );
            } else {
                println!("run: frames=0");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("运行失败：{err}");
            ExitCode::from(1)
        }
    }
}

fn bench() -> ExitCode {
    const N: usize = 10_000;
    let mut world = World::new();

    let start = Instant::now();
    let mut keys = Vec::with_capacity(N);
    for i in 0..N {
        keys.push(world.spawn((
            Transform {
                position: [i as f32, 0.0, 0.0],
                ..Transform::default()
            },
            Velocity::default(),
        )));
    }
    let spawn = start.elapsed();

    let query_start = Instant::now();
    let mut sum = 0.0f64;
    world.for_each::<Transform>(|_, transform| sum += transform.position[0] as f64);
    let query = query_start.elapsed();
    let expected = (0..N).map(|i| i as i32).sum::<i32>() as f64;
    if sum != expected {
        eprintln!("查询结果不对：sum={sum} expected={expected}");
        return ExitCode::from(1);
    }

    let despawn_start = Instant::now();
    for key in keys {
        if !world.despawn(key) {
            eprintln!("despawn 失败：{key:?}");
            return ExitCode::from(1);
        }
    }
    let despawn = despawn_start.elapsed();
    if !world.is_empty() {
        eprintln!("despawn 之后世界不为空：{}", world.len());
        return ExitCode::from(1);
    }

    println!(
        "xgc bench: n={N} spawn={spawn:?} query={query:?} despawn={despawn:?} revision={}",
        world.revision()
    );
    ExitCode::SUCCESS
}
