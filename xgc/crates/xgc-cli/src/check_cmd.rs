//! `xgc check` 只读：按输入选择 schema、单世界或原生项目。

use std::path::Path;
use std::process::ExitCode;

use xgc_reflect::Registry;
use xgc_store::load_world;
use xgc_world::World;

mod project;
pub(crate) use project::ui_text;

pub fn check(path: Option<&str>) -> ExitCode {
    let registry = xgc_world::builtin_registry();
    let diagnostics = registry.validate();
    if !diagnostics.is_empty() {
        for diagnostic in diagnostics {
            eprintln!("{diagnostic}");
        }
        return ExitCode::from(1);
    }

    let Some(path) = path else {
        println!("check: {} 个组件，schema 语义 OK", registry.len());
        return ExitCode::SUCCESS;
    };
    let target = Path::new(path);
    if target.file_name().is_some_and(|name| name == "project.xgc") {
        return print_project(project::check(target));
    }
    if target.is_dir() {
        return print_project(project::check(&target.join("project.xgc")));
    }
    check_world(target, &registry)
}

#[derive(Default)]
struct ProjectCheckReport {
    name: String,
    scenes: usize,
    entities: usize,
    prefabs: usize,
    scripts: usize,
    assets: usize,
    system_glyphs: std::collections::BTreeMap<char, String>,
    problems: Vec<String>,
}

fn print_project(result: Result<ProjectCheckReport, String>) -> ExitCode {
    let report = match result {
        Ok(report) => report,
        Err(err) => {
            eprintln!("项目检查失败：{err}");
            return ExitCode::from(1);
        }
    };
    println!(
        "check: project={} scenes={} entities={} prefabs={} scripts={} assets={} problems={}",
        report.name,
        report.scenes,
        report.entities,
        report.prefabs,
        report.scripts,
        report.assets,
        report.problems.len()
    );
    // 只提示每个码点的第一次使用，不改变问题计数和退出码。
    for (ch, origin) in &report.system_glyphs {
        println!(
            "  warning: [text.system_font] {origin} U+{:04X} 依赖系统字体，请在目标机复核",
            *ch as u32
        );
    }
    if report.problems.is_empty() {
        println!("check: OK");
        return ExitCode::SUCCESS;
    }
    for problem in report.problems {
        println!("  problem: {problem}");
    }
    ExitCode::from(2)
}

fn check_world(path: &Path, registry: &Registry) -> ExitCode {
    let data = match load_world(path) {
        Ok(data) => data,
        Err(err) => {
            eprintln!("读取世界失败：{err}");
            return ExitCode::from(1);
        }
    };
    let diagnostics = World::validate_data(&data, registry);
    if diagnostics.is_empty() {
        println!(
            "check: {} 个组件，schema 语义 OK；世界 {} 个实体，revision {}",
            registry.len(),
            data.entities.len(),
            data.revision
        );
        ExitCode::SUCCESS
    } else {
        for diagnostic in diagnostics {
            eprintln!("{diagnostic}");
        }
        ExitCode::from(2)
    }
}
