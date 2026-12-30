//! 体检结果来自独立进程的磁盘快照，定位前用作者世界和当前资源目录复核。
use super::EditorApp;
use crate::resource_ops::{Binding, Library, Usage};
use xgc_host::build_progress::Reference;

const CHANGED: &str = "Reference changed. Run Check Project again.";

fn binding(site: &Reference) -> Option<Binding> {
    let slot = match site.kind.as_str() {
        "Model" => Binding::Model,
        "Material" => Binding::Material,
        "Audio" => Binding::Audio,
        "Animation" => Binding::Clip,
        "Script" => {
            let index = site
                .field
                .strip_prefix("paths[")?
                .strip_suffix(']')?
                .parse()
                .ok()?;
            Binding::Script(Some(index))
        }
        _ => return None,
    };
    (slot.field_path() == site.field).then_some(slot)
}

pub(super) fn button(ui: &mut eframe::egui::Ui, site: &Reference) -> bool {
    let prefab = xgc_base::path::is_prefab_path(std::path::Path::new(&site.document));
    let label = if prefab {
        "Locate Source"
    } else {
        "Locate Field"
    };
    binding(site).is_some() && ui.small_button(label).clicked()
}

impl EditorApp<'_> {
    fn checked_usage(&self, site: &Reference) -> Result<Usage, &'static str> {
        let project = self.state.project.as_ref().ok_or("Open a project first.")?;
        let slot = binding(site).ok_or(CHANGED)?;
        let scan = self.state.browser_assets();
        if scan.failed.is_some() {
            return Err("Incomplete asset index. Check folder access and retry.");
        }
        let library = Library::collect(
            project.root(),
            &scan.files,
            &project.manifest().search_paths,
        );
        let path = library.resolve(slot, &site.value);
        if site.resolved.as_deref() != path {
            return Err(CHANGED);
        }
        let document = site.document.replace('\\', "/");
        // 重新生成带完整挂载列表的 Usage，切场确认期间换槽也必须拒绝。
        let refs = self.state.resource_references(slot, &library, &scan.files);
        let mut matches = refs.rows(path).iter().filter(|row| {
            row.source == document
                && row.entity.raw() == site.entity
                && row.slot == slot
                && row.reference == site.value
        });
        let row = matches.next().ok_or(CHANGED)?;
        if matches.next().is_some() {
            return Err("Ambiguous reference. Inspect it in Resource Picker.");
        }
        Ok(row.clone())
    }

    pub(super) fn locate_checked(&mut self, site: &Reference) {
        if self.state.is_playing() {
            self.status = Some("Stop Play before locating references.".into());
            return;
        }
        if !self.name_ready() || !self.resource_ready() {
            return;
        }
        let row = match self.checked_usage(site) {
            Ok(row) => row,
            Err(err) => {
                self.status = Some(err.into());
                return;
            }
        };
        if row.prefab {
            self.refresh_assets();
            self.visit_source(row.source);
        } else if self.state.current_scene() == Some(row.source.as_str()) {
            if self
                .state
                .inspector_pin()
                .is_some_and(|pin| pin != row.entity)
            {
                self.status = Some("Unlock Inspector to locate this field.".into());
                return;
            }
            self.show_inspector();
            self.reveal_resource(row.entity, row.slot);
        } else {
            self.request_scene_selection(row.source.clone(), Some(Box::new(row)));
        }
    }
}
