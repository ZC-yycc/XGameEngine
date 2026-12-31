//! 声明序号是打开工程时确定的身份。缺项与多余许可分别报告，不能替另一项归因。
pub(crate) mod imports;
pub(crate) mod review;
use super::{Issue, Kind, PlayLog};
use xgc_host::native::NativePluginTrust;
use xgc_store::{project::NativeGrantReport, NativePluginDeclaration, ProjectSession};

pub(crate) struct Denial {
    pub(crate) raw: String,
    pub(crate) reason: String,
    pub(crate) missing: Vec<usize>,
}

/// 详情和试玩都只核对启动者提供的授权与打开时的完整声明集。
pub(crate) fn startup(
    trust: NativePluginTrust<'_>,
    declarations: &[NativePluginDeclaration],
) -> Result<(), Denial> {
    trust.check(declarations).map_err(|raw| {
        let (reason, missing) = match trust.review(declarations) {
            Ok(report) => (grant_reason(&report), report.missing),
            Err(_) => ("Invalid plugin declaration".into(), Vec::new()),
        };
        Denial {
            raw,
            reason,
            missing,
        }
    })
}

pub(crate) fn plugin_name(project: &ProjectSession, index: usize) -> &str {
    let components = project.project_components();
    components
        .registry()
        .f32_schemas()
        .find_map(|s| {
            let (owner, name) = components.plugin_source(xgc_reflect::ComponentId(s.id))?;
            (owner == index).then_some(name)
        })
        .unwrap_or(&project.manifest().native_plugins[index].library)
}

pub(crate) fn file_failure(project: &ProjectSession, error: &str) -> String {
    let path = project
        .manifest()
        .native_plugins
        .iter()
        .flat_map(|decl| decl.paths())
        .find(|path| error.contains(&format!("（{path}）")));
    let mut reason = if error.contains("native_plugins.library_sha256")
        || error.contains("native_plugins.metadata_sha256")
    {
        "Plugin file verification failed. SHA-256 mismatch".to_owned()
    } else {
        "Plugin file verification failed. Recheck project.xgc and both files".to_owned()
    };
    if let Some(path) = path {
        reason.push_str(&format!("   {path}"));
    }
    reason
}

pub(crate) fn grant_reason(report: &NativeGrantReport) -> String {
    let mut reasons = Vec::new();
    if report.duplicate {
        reasons.push("Duplicate startup grant".into());
    }
    match report.missing.len() {
        0 => {}
        1 => reasons.push("Missing startup grant".into()),
        n => reasons.push(format!("{n} missing startup grants")),
    }
    if report.extra > 0 {
        reasons.push(format!("Unmatched startup grants   {}", report.extra));
    }
    reasons.join("   ·   ")
}

impl PlayLog {
    pub(crate) fn blocked(
        &mut self,
        project: Option<&ProjectSession>,
        missing: &[usize],
        message: String,
    ) {
        let reference = match project {
            None => "Startup permissions".into(),
            Some(project) => {
                let count = project.manifest().native_plugins.len();
                if count == 0 {
                    "Startup permissions".into()
                } else {
                    (0..count)
                        .filter(|i| missing.is_empty() || missing.contains(i))
                        .map(|i| plugin_name(project, i))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            }
        };
        self.push(Issue {
            scene: self.scene.clone(),
            kind: Kind::Plugin,
            script: None,
            entity: None,
            reference,
            source: None,
            line: None,
            message,
        });
    }
}
