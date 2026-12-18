use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_manifest_write(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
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
            ui.add(
                egui::TextEdit::singleline(&mut self.output_path)
                    .desired_width(360.0)
                    .hint_text(tr(language, "Explicit output path", "明确的输出路径")),
            );
            ui.checkbox(
                &mut self.confirm_write,
                tr(language, "Confirm exact path", "确认此路径"),
            );
            if ui
                .add_enabled(
                    self.manifest.is_some(),
                    egui::Button::new(tr(language, "Write", "写入")),
                )
                .clicked()
            {
                self.write_manifest();
            }
        });
        ui.small(tr(
            language,
            "Writing creates or replaces only the path above. Draft edits remain in memory until confirmed.",
            "写入只会创建或替换上方路径；草稿修改在确认前只保留在内存中。",
        ));
        if let Some(message) = &self.save_message {
            ui.colored_label(
                if message.contains("failed") || message.contains("请") {
                    egui::Color32::LIGHT_RED
                } else {
                    egui::Color32::LIGHT_GREEN
                },
                message,
            );
        }
    }
}
