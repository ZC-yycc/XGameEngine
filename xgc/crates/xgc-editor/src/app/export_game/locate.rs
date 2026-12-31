//! 体检结果来自独立进程的磁盘快照，定位前用作者世界和当前资源目录复核。
use super::EditorApp;
use crate::build_ops::locate::binding;
use xgc_host::build_progress::Reference;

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
    pub(super) fn locate_checked(&mut self, site: &Reference) {
        if self.state.is_playing() {
            self.status = Some("Stop Play before locating references.".into());
            return;
        }
        if !self.name_ready() || !self.model_ready() {
            return;
        }
        let row = match self.state.checked_usage(site) {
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
