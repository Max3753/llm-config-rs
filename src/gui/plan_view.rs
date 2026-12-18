use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_plan(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Read-only plan preview", "只读计划预览"));
        let mut target_changed = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(language, "Target", "目标"));
            egui::ComboBox::from_id_salt("gui-target")
                .selected_text(&self.target)
                .show_ui(ui, |ui| {
                    for target in ["opencode", "dsh", "codex"] {
                        if ui.selectable_label(self.target == target, target).clicked() {
                            target_changed = Some(target.to_string());
                        }
                    }
                });
        });
        if let Some(target) = target_changed {
            self.select_target_config(target, None);
        }
        ui.horizontal(|ui| {
            ui.label(tr(language, "Config path", "配置文件路径"));
            ui.text_edit_singleline(&mut self.config_path);
        });
        if ui
            .button(tr(language, "Preview plan", "预览计划"))
            .clicked()
        {
            self.refresh_plan();
        }
        if let Some(error) = &self.plan_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if self.plan_loaded {
            status_badge(
                ui,
                format!(
                    "{} {}",
                    self.plan.len(),
                    tr(language, "provider changes", "项服务商变更")
                ),
                if self.plan.is_empty() {
                    egui::Color32::LIGHT_GREEN
                } else {
                    egui::Color32::YELLOW
                },
            );
        }
        for change in &self.plan {
            ui.horizontal(|ui| {
                ui.monospace(&change.id);
                status_badge(
                    ui,
                    change_kind_label(&change.kind),
                    change_kind_color(&change.kind),
                );
            });
        }
        if self.plan_loaded && self.plan.is_empty() && self.plan_error.is_none() {
            ui.label(tr(language, "No changes required", "无需变更"));
        } else if !self.plan_loaded && self.plan_error.is_none() {
            ui.label(tr(language, "No plan loaded", "尚无计划结果"));
        }
    }
}
