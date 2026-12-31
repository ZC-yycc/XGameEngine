//! 只复制需要的场景组件与资源。所有写回、失效和恢复都发生在每项测试自己的工程里。
use super::{static_project, Scratch, SPINNER};
use std::{fs, path::Path};
use xgc_base::EntityId;
use xgc_reflect::{Component, Value};
use xgc_world::{AudioSource, Script};

pub(crate) const BLUE: &str = "guid://17e23593a51c476c2f1047b0ca0c4389";
pub(crate) const GROUND: EntityId = EntityId::from_raw(12);

pub(crate) const SPIN: &str = "guid://3f3d4e9022e87bbfb39cb545d47fafa5";
pub(crate) const JUMP: &str = "guid://036592f00d77acad5ddd43913b3c90d8";
pub(crate) const START: &str = "Scripts/start.lua";
pub(crate) const END: &str = "Scripts/end.lua";

pub(crate) const BEEP: &str = "guid://9b1f53440712e1c691708b1f952e9208";
pub(crate) const OLD: &str = "Resources/Beep.wav";
pub(crate) const NEW: &str = "Resources/Click.wav";

pub(crate) fn material_project() -> Scratch {
    let tmp = static_project();
    let root = &tmp.0;
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    data.entities.retain(|e| e.id == GROUND);
    xgc_store::save_world(&root.join("showcase.json"), &data).unwrap();
    fs::create_dir_all(root.join("Resources")).unwrap();
    for file in [
        "Concrete.mat",
        "Concrete.mat.meta",
        "BlueGloss.mat",
        "BlueGloss.mat.meta",
    ] {
        fs::copy(
            src.join("Resources/Materials").join(file),
            root.join("Resources").join(file),
        )
        .unwrap();
    }
    fs::write(root.join("Resources/wrong.lua"), "return {}").unwrap();
    tmp
}

pub(crate) fn script_project(paths: &[&str]) -> Scratch {
    let tmp = static_project();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    data.entities.retain(|e| e.id == SPINNER);
    let scripts = data.entities[0]
        .components
        .iter_mut()
        .find(|c| c.component == Script::ID)
        .unwrap();
    scripts.fields[0].1 = Value::List(paths.iter().map(|s| Value::String(s.to_string())).collect());
    xgc_store::save_world(&tmp.0.join("showcase.json"), &data).unwrap();
    let dir = tmp.0.join("Scripts");
    fs::create_dir_all(&dir).unwrap();
    for f in [
        "Spinner.lua",
        "Spinner.lua.meta",
        "Jumper.lua",
        "Jumper.lua.meta",
    ] {
        fs::copy(src.join("Scripts").join(f), dir.join(f)).unwrap();
    }
    fs::write(tmp.0.join(START), "error('preview must not execute')").unwrap();
    fs::write(tmp.0.join(END), "function start(ctx) end").unwrap();
    fs::write(dir.join("bad.lua"), "-- invalid\nlocal =").unwrap();
    fs::write(dir.join("wrong.mat"), "()").unwrap();
    tmp
}

pub(crate) fn pulse(path: &Path) {
    let mut samples = vec![0.; 8000];
    for (i, sample) in samples.iter_mut().take(500).enumerate() {
        *sample = (if i % 2 == 0 { 0.01 } else { -0.01 }) * (1. - i as f32 / 500.);
    }
    xgc_sim::write_wav_mono(path, 8000, &samples).unwrap();
}

pub(crate) fn audio_project(reference: &str) -> Scratch {
    let tmp = static_project();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    data.entities.retain(|e| e.id == SPINNER);
    let field = |id| {
        data.entities[0]
            .components
            .iter()
            .position(|c| c.component == id)
            .unwrap()
    };
    let (script, audio) = (field(Script::ID), field(AudioSource::ID));
    data.entities[0].components[script].fields[0].1 =
        Value::List(vec![Value::String("Scripts/fx.lua".into())]);
    data.entities[0].components[audio].fields[0].1 = Value::String(reference.into());
    xgc_store::save_world(&tmp.0.join("showcase.json"), &data).unwrap();
    for dir in ["Resources", "Scripts", "Library"] {
        fs::create_dir_all(tmp.0.join(dir)).unwrap();
    }
    for file in ["Beep.wav", "Beep.wav.meta"] {
        fs::copy(
            src.join("Resources/Audio").join(file),
            tmp.0.join("Resources").join(file),
        )
        .unwrap();
    }
    pulse(&tmp.0.join(NEW));
    fs::write(tmp.0.join("Resources/Bad.wav"), "bad").unwrap();
    fs::write(tmp.0.join("Resources/Unsupported.ogg"), "bad").unwrap();
    fs::write(
        tmp.0.join("Scripts/fx.lua"),
        "-- 'Click.wav'\nlocal fx = [[Beep.wav]]\nlocal also = 'Resources/Beep.wav'",
    )
    .unwrap();
    fs::write(tmp.0.join("Scripts/unused.lua"), "local fx = 'Click.wav'").unwrap();
    let manifest = tmp.0.join("project.xgc");
    let mut project = xgc_store::load_project(&manifest).unwrap();
    project.search_paths = vec!["Library".into(), "Resources".into()];
    xgc_store::save_project(&manifest, &project).unwrap();
    tmp
}
