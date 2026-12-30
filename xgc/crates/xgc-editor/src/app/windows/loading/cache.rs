//! 只在窗口可见时借用驻留行，不触发资产解析，也不读取候选世界的缓存。
use super::{egui, EditorApp, Ui, BLUE, GOLD, GREEN, MUTED};
use xgc_render::ModelState;

#[derive(Default)]
pub(in crate::app::windows) struct View {
    pub(super) open: bool,
    search: String,
}

impl EditorApp<'_> {
    pub(super) fn models_panel(&mut self, ui: &mut Ui) {
        let Some(viewport) = &mut self.viewport else {
            ui.label("Render a view to inspect loaded models.");
            return;
        };
        let renderer = &mut viewport.renderer;
        let query = &mut self.windows.models.search;
        let mut retry = false;
        let mut rows = renderer.model_states().collect::<Vec<_>>();
        let count = |s: ModelState| rows.iter().filter(|(_, state)| *state == s).count();
        let failed = count(ModelState::Failed);
        let pending = count(ModelState::Pending);
        let cache = renderer.meshes();
        let budget = cache.budget_bytes();
        let wait = renderer.visible_prefetch_wait();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Viewport models");
            ui.label(self.state.diagnostic_scene());
            if self.windows.zoom.is_some() {
                ui.colored_label(GOLD, "Drawing suspended");
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(GREEN, format!("CPU    {}", cache.len()));
            ui.label(format!(
                "{:.1} KiB / {:.1} MiB",
                cache.bytes() as f64 / 1024.,
                budget as f64 / 1048576.
            ))
            .on_hover_text("Estimated model memory and CPU cache budget. GPU memory is excluded.");
            ui.label(format!(
                "GPU meshes    {}    Skinned    {}",
                renderer.gpu_mesh_count(),
                renderer.gpu_skin_mesh_count()
            ));
        });
        if budget > 0 && cache.bytes() > budget {
            ui.colored_label(GOLD, "CPU cache over budget");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Prefetch    {pending} in flight"));
            ui.colored_label(
                if failed > 0 { GOLD } else { MUTED },
                format!("{failed} in cooldown"),
            );
            retry = ui
                .add_enabled(failed > 0, egui::Button::new("Retry Prefetch"))
                .on_hover_text("End cooldown. Eligible models are retried on the next render.")
                .clicked();
        });
        ui.colored_label(MUTED,format!("Last view wait    {:.3} ms",wait.total.as_secs_f64()*1000.))
        .on_hover_text(format!("Waiting for visible models only\nBefore read    {:.3} ms\nRead    {:.3} ms\nDecode    {:.3} ms\nUpload    {:.3} ms\nOther    {:.3} ms",
        wait.before_read.as_secs_f64()*1000.,wait.read.as_secs_f64()*1000.,wait.decode.as_secs_f64()*1000.,wait.upload.as_secs_f64()*1000.,wait.other().as_secs_f64()*1000.));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(query)
                    .desired_width(244.)
                    .hint_text("Filter model path or GUID"),
            );
            if ui
                .add_enabled(!query.is_empty(), egui::Button::new("Clear Filter"))
                .clicked()
            {
                query.clear();
            }
        });
        let filter = query.trim().to_lowercase();
        if !filter.is_empty() {
            rows.retain(|(name, _)| name.to_lowercase().contains(&filter));
        }
        let rank = |state: ModelState| match state {
            ModelState::Failed => (0, 0),
            ModelState::Pending => (1, 0),
            ModelState::Resident { bytes, .. } => (2, usize::MAX - bytes),
        };
        rows.sort_unstable_by_key(|(key, state)| (rank(*state), *key));
        ui.separator();
        if rows.is_empty() {
            ui.colored_label(
                MUTED,
                if filter.is_empty() {
                    "No models in this viewport"
                } else {
                    "No matching models"
                },
            );
        }
        let height = ui.text_style_height(&egui::TextStyle::Body).max(22.);
        egui::ScrollArea::vertical().auto_shrink([false;2]).show_rows(ui,height,rows.len(),|ui,range|{
            for (name,state) in &rows[range]{
                ui.horizontal(|ui|{
                    let (label,color,detail)=match state {
                        ModelState::Pending=>("In flight".to_string(),BLUE,"Waiting for background delivery".into()),
                        ModelState::Failed=>("Failed".to_string(),GOLD,"Background load failed. Check the model file and retry.".into()),
                        ModelState::Resident{bytes,age,rigid,skin}=>(
                            format!("{:.1} KiB",*bytes as f64/1024.),GREEN,
                            format!("CPU    {bytes} bytes\nLast used    {age} view frames ago\nStatic GPU entry    {rigid}\nSkin GPU entry    {skin}"))
                    };
                    ui.add_sized([90.,height],egui::Label::new(egui::RichText::new(label).color(color)).truncate()).on_hover_text(detail);
                    if ui.small_button("Copy").on_hover_text("Copy model reference").clicked(){ui.ctx().copy_text(name.to_string());}
                    ui.add(egui::Label::new(*name).truncate()).on_hover_text(*name);
                });
            }
        });
        if retry {
            renderer.retry_prefetch();
            ui.ctx().request_repaint();
        }
    }
}
