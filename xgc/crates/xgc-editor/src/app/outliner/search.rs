//! 层级过滤菜单直接列出注册表中的在用组件。
use super::egui;
use crate::EditorState;
use xgc_reflect::ComponentId;

pub(super) fn filter_menu(
    ui: &mut egui::Ui,
    state: &EditorState,
    query: &mut String,
    hide_id: &mut bool,
    flags: &mut crate::scene_view::flags::SceneFlags,
) -> bool {
    let mut open = false;
    ui.menu_button("Filter", |ui| {
        open = true;
        let mut show_id = !*hide_id;
        if ui.checkbox(&mut show_id, "Show IDs").changed() {
            *hide_id = !show_id;
        }
        flags.reset_menu(ui);
        ui.separator();
        let active: Vec<_> = query.split_whitespace().collect();
        let mut types = state.component_registry().schema().types;
        types.retain(|ty| {
            state.world().count_component(ComponentId(ty.id)) > 0
                || active
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&format!("t:{}", ty.name)))
        });
        // 实例筛选沿用组件条件，菜单开关和手输查询只有一份状态。
        let prefab = <super::PrefabInstance as xgc_reflect::Component>::NAME;
        types
            .sort_unstable_by(|a, b| (a.name != prefab, &a.name).cmp(&(b.name != prefab, &b.name)));
        let mut next = None;
        super::scroll_style(ui);
        // 菜单初次展开时完整显示十行，避免底部只出现半个组件名。
        let row_height = 24.;
        let gap = ui.spacing().item_spacing.y;
        egui::ScrollArea::vertical()
            .max_height((row_height + gap) * 10. - gap)
            .show(ui, |ui| {
                ui.set_width(210.);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.spacing_mut().interact_size.y = row_height;
                if types.is_empty() {
                    ui.label("No components in this scene");
                }
                for ty in types {
                    let name = ty.name;
                    let token = format!("t:{name}");
                    let checked = active.iter().any(|s| s.eq_ignore_ascii_case(&token));
                    if ui
                        .with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                            let label = if name == prefab {
                                "Instances only"
                            } else {
                                &name
                            };
                            ui.selectable_label(checked, label).on_hover_text(&token)
                        })
                        .inner
                        .clicked()
                    {
                        let mut terms: Vec<_> = active
                            .iter()
                            .copied()
                            .filter(|s| !s.eq_ignore_ascii_case(&token))
                            .collect();
                        if !checked {
                            terms.push(&token);
                        }
                        next = Some(terms.join(" "));
                        ui.close_menu();
                    }
                }
            });
        if let Some(text) = next {
            *query = text;
            open = false;
        }
    });
    open
}
