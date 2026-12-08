//! `xgc migrate`：旧场景、旧项目和早期原生项目的离线迁移入口。
//!
//! 项目先过只读检查，再用同级暂存目录发布，避免留下半份项目。

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::ExitCode;

use xgc_migrate::{
    migrate_dir, migrate_old_project_with_plugins, migrate_str, render_lua_api_report,
    PluginMigration, ProjectMigrationError,
};
use xgc_script::mounted_lua_api;
use xgc_store::save_snapshot;

pub(crate) fn migrate(mut args: impl Iterator<Item = String>) -> ExitCode {
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        eprintln!("用法：xgc migrate <旧.ron|旧目录> <新.json|新目录> [--dry-run] [--plugin-map <映射.json>]");
        return ExitCode::from(2);
    };
    let mut dry_run = false;
    let mut map = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--dry-run" if !dry_run => dry_run = true,
            "--plugin-map" if map.is_none() => match args.next() {
                Some(path) if !path.is_empty() && !path.starts_with("--") => map = Some(path),
                _ => {
                    eprintln!("--plugin-map 需要映射 JSON 路径");
                    return ExitCode::from(2);
                }
            },
            _ => {
                eprintln!("未知或重复参数：{flag}");
                return ExitCode::from(2);
            }
        }
    }
    let root = Path::new(&input);
    let destination = Path::new(&output);
    let is_dir = root.is_dir();
    let is_native = is_dir
        && !matches!(fs::symlink_metadata(root.join("project.xgc")), Err(err) if err.kind() == ErrorKind::NotFound);
    let is_old_project = is_dir && root.join("project.ron").is_file();
    if is_native || is_old_project {
        let plugins = match map
            .as_deref()
            .map(Path::new)
            .map(PluginMigration::open)
            .transpose()
        {
            Ok(plugins) => plugins,
            Err(err) => {
                eprintln!("项目迁移失败：{err}");
                return ExitCode::from(2);
            }
        };
        return if is_native {
            crate::upgrade_project::upgrade(root, destination, dry_run, plugins.as_ref())
        } else {
            migrate_project(root, destination, dry_run, plugins.as_ref())
        };
    }
    if map.is_some() {
        eprintln!("--plugin-map 只适用于包含 project.ron 或 project.xgc 的项目目录");
        return ExitCode::from(2);
    }
    if is_dir {
        if dry_run {
            eprintln!("dry-run 只支持旧项目目录（需要 project.ron）或单个场景 .ron");
            return ExitCode::from(2);
        }
        return match migrate_dir(root, destination) {
            Ok(batch) => {
                for failure in &batch.failures {
                    eprintln!("migrate 失败：{failure}");
                }
                println!(
                    "migrate: {} 个场景，{} 个实体，{} 个带旧组件，{} 个组件已映射，{} 个父节点缺失，{} 个失败 -> {}",
                    batch.scenes,
                    batch.entities,
                    batch.with_old_components,
                    batch.mapped_components,
                    batch.missing_parents,
                    batch.failures.len(),
                    output
                );
                if batch.failures.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(err) => {
                eprintln!("批量迁移失败：{err}");
                ExitCode::from(1)
            }
        };
    }
    let text = match fs::read_to_string(root) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("读取旧场景失败：{err}");
            return ExitCode::from(1);
        }
    };
    let (data, report) = match migrate_str(&text) {
        Ok(result) => result,
        Err(err) => {
            eprintln!("迁移失败：{err}");
            return ExitCode::from(1);
        }
    };
    let suffix = if dry_run {
        "（dry-run，未写盘）"
    } else {
        if let Err(err) = save_snapshot(destination, &data) {
            eprintln!("写入迁移结果失败：{err}");
            return ExitCode::from(1);
        }
        ""
    };
    println!(
        "migrate: {} 个实体，{} 个带旧组件，{} 个组件已映射，{} 个父节点缺失 -> {output}{suffix}",
        report.entities,
        report.with_old_components,
        report.mapped_components,
        report.missing_parents,
    );
    ExitCode::SUCCESS
}

fn migrate_project(
    input: &Path,
    output: &Path,
    dry_run: bool,
    plugins: Option<&PluginMigration>,
) -> ExitCode {
    match migrate_old_project_with_plugins(input, output, dry_run, plugins) {
        Ok(report) => {
            println!("{}", report.render());
            // 接口对照是迁移提示。宿主无法启动时仍保留文件转换的原退出码。
            match mounted_lua_api() {
                Ok(api) => println!(
                    "{}",
                    render_lua_api_report(&api.globals, &api.standard_globals, &api.namespace)
                ),
                Err(err) => println!("  lua-api: unavailable ({err})"),
            }
            ExitCode::SUCCESS
        }
        Err(ProjectMigrationError::Problems(problems)) => {
            eprintln!("项目体检未通过（{} 个问题），未开始迁移：", problems.len());
            for problem in problems {
                eprintln!("  {problem}");
            }
            ExitCode::from(2)
        }
        Err(err @ ProjectMigrationError::Check(_)) => {
            eprintln!("项目迁移失败：{err}");
            ExitCode::from(1)
        }
        Err(err @ ProjectMigrationError::OutputExists(_)) => {
            eprintln!("项目迁移失败：{err}");
            ExitCode::from(2)
        }
        Err(err) => {
            eprintln!("项目迁移失败：{err}");
            ExitCode::from(1)
        }
    }
}
