use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_manifest_write(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Save manifest", "保存配置清单"));
        status_badge(
            ui,
            if self.manifest_dirty {
                tr(language, "Unsaved draft changes", "有未写入的草稿修改")
            } else {
                tr(language, "Manifest is unchanged", "配置清单没有未写入修改")
            },
            if self.manifest_dirty {
                egui::Color32::YELLOW
            } else {
                egui::Color32::LIGHT_GREEN
            },
        );
        ui.horizontal(|ui| {
            ui.label(tr(language, "Output path", "输出路径"));
            ui.text_edit_singleline(&mut self.output_path);
        });
        ui.checkbox(
            &mut self.confirm_write,
            tr(
                language,
                "I confirm writing to this exact path",
                "我确认写入此路径",
            ),
        );
        if ui
            .button(tr(language, "Write to path", "写入指定路径"))
            .clicked()
        {
            self.write_manifest();
        }
        if let Some(message) = &self.save_message {
            ui.label(message);
        }
    }
}
