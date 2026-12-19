use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_manifest_write(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        egui::Frame::none()
            .fill(if self.manifest_dirty {
                egui::Color32::from_rgb(35, 48, 48)
            } else {
                egui::Color32::from_rgb(29, 34, 41)
            })
            .stroke(egui::Stroke::new(
                1.0_f32,
                if self.manifest_dirty {
                    egui::Color32::from_rgb(71, 150, 143)
                } else {
                    egui::Color32::from_rgb(51, 61, 70)
                },
            ))
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(tr(language, "Write manifest", "写入配置清单"));
                    status_badge(
                        ui,
                        if self.manifest_dirty {
                            tr(language, "Draft not written", "草稿尚未写入")
                        } else {
                            tr(language, "No pending changes", "没有待写入修改")
                        },
                        if self.manifest_dirty {
                            egui::Color32::YELLOW
                        } else {
                            egui::Color32::LIGHT_GREEN
                        },
                    );
                    ui.separator();
                    ui.label(tr(language, "Output", "输出"));
                    let path_response = ui.add(
                        egui::TextEdit::singleline(&mut self.output_path)
                            .desired_width(360.0)
                            .hint_text(tr(language, "Explicit output path", "明确的输出路径")),
                    );
                    if path_response.changed() {
                        self.confirm_write = false;
                        self.confirm_overwrite = false;
                    }
                    if ui
                        .button(tr(language, "Browse...", "浏览…"))
                        .on_hover_text(tr(
                            language,
                            "Choose a file in Explorer",
                            "通过资源管理器选择文件",
                        ))
                        .clicked()
                    {
                        if let Some(path) = choose_manifest_save_path(&self.output_path) {
                            self.output_path = path;
                            self.confirm_write = false;
                            self.confirm_overwrite = false;
                        }
                    }
                    let output_exists = !self.output_path.trim().is_empty()
                        && Path::new(&normalize_path_input(&self.output_path)).exists();
                    if output_exists {
                        ui.checkbox(
                            &mut self.confirm_overwrite,
                            tr(language, "Confirm overwrite", "确认覆盖已有文件"),
                        );
                    }
                    ui.checkbox(
                        &mut self.confirm_write,
                        tr(language, "Confirm exact path", "确认此路径"),
                    );
                    if ui
                        .add_enabled(
                            self.manifest.is_some()
                                && (!output_exists || self.confirm_overwrite),
                            egui::Button::new(tr(language, "Write", "写入"))
                                .fill(egui::Color32::from_rgb(30, 94, 104)),
                        )
                        .clicked()
                    {
                        self.write_manifest();
                    }
                });
                ui.small(tr(
                    language,
                    "A new path is created; an existing path is replaced atomically after both confirmations. Draft edits remain in memory until confirmed.",
                    "新路径会创建文件；已有路径在完成两项确认后以原子方式替换。草稿修改在确认前只保留在内存中。",
                ));
            });
        if let Some(message) = &self.save_message {
            ui.colored_label(
                if is_error_message(message) {
                    egui::Color32::LIGHT_RED
                } else {
                    egui::Color32::LIGHT_GREEN
                },
                message,
            );
        }
    }
}
