use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_plan(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Target plan and apply", "目标计划与应用"));
        ui.small(tr(
            language,
            "Compare the selected target file with the current manifest before applying changes.",
            "在应用变更前，比较所选目标文件与当前配置清单。",
        ));
        let mut target_changed = None;
        let mut preview_clicked = false;
        let mut apply_clicked = false;
        let mut config_path_changed = false;
        let detected_targets = self.doctor_report.detected_targets.clone();
        surface_frame(ui).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(tr(language, "Target", "目标")).strong());
                egui::ComboBox::from_id_salt("gui-target")
                    .selected_text(&self.target)
                    .show_ui(ui, |ui| {
                        for target in ["opencode", "dsh", "codex"]
                            .into_iter()
                            .filter(|target| detected_targets.iter().any(|item| item == target))
                        {
                            if ui.selectable_label(self.target == target, target).clicked() {
                                target_changed = Some(target.to_string());
                            }
                        }
                        if detected_targets.is_empty() {
                            ui.label(tr(language, "No detected target", "没有检测到目标"));
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(tr(language, "Config path", "配置文件路径")).strong());
                config_path_changed = ui
                    .add_sized(
                        [ui.available_width(), 0.0],
                        egui::TextEdit::singleline(&mut self.config_path),
                    )
                    .changed();
            });
            preview_clicked = ui
                .button(tr(language, "Preview plan", "预览计划"))
                .clicked();
        });
        if let Some(target) = target_changed {
            self.select_target_config(target, None);
        }
        if config_path_changed {
            self.reset_plan();
        }
        if preview_clicked {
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
        if self.plan_loaded && !self.plan.is_empty() {
            ui.add_space(8.0);
            surface_frame(ui).show(ui, |ui| {
                ui.strong(tr(language, "Apply to target", "应用到目标"));
                ui.small(tr(
                    language,
                    "This writes only the selected target configuration. The current file is backed up to one managed .llm-config-rs.bak copy, then verified after replacement.",
                    "这只会写入当前选择的目标配置。现行文件会先备份为一个托管的 .llm-config-rs.bak 副本，替换后重新校验。",
                ));
                if self.manifest_dirty {
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        tr(
                            language,
                            "The manifest has unsaved changes. Save it before applying.",
                            "配置清单有未保存修改，请先保存再应用。",
                        ),
                    );
                }
                ui.checkbox(
                    &mut self.apply_confirmation,
                    tr(
                        language,
                        "I confirm writing this target configuration",
                        "我确认写入此目标配置",
                    ),
                );
                apply_clicked = ui
                    .add_enabled(
                        !self.manifest_dirty && self.apply_confirmation,
                        egui::Button::new(format!(
                            "{} {}",
                            tr(language, "Apply to", "应用到"),
                            self.target
                        ))
                        .fill(egui::Color32::from_rgb(119, 76, 36)),
                    )
                    .clicked();
            });
        }
        if apply_clicked {
            self.apply_target_config();
        }
        if let Some(message) = &self.apply_message {
            ui.colored_label(
                if message.contains("not applied") || message.contains("未应用") {
                    egui::Color32::LIGHT_RED
                } else {
                    egui::Color32::LIGHT_GREEN
                },
                message,
            );
        }
        if !self.plan.is_empty() {
            surface_frame(ui).show(ui, |ui| {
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
            });
        }
        if self.plan_loaded && self.plan.is_empty() && self.plan_error.is_none() {
            surface_frame(ui).show(ui, |ui| {
                status_badge(
                    ui,
                    tr(language, "No changes required", "无需变更"),
                    egui::Color32::LIGHT_GREEN,
                );
            });
        } else if !self.plan_loaded && self.plan_error.is_none() {
            ui.label(tr(language, "No plan loaded", "尚无计划结果"));
        }
    }
}
