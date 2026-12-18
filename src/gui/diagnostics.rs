use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_secret_status(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Key reference status", "密钥引用状态"));
        if ui
            .button(tr(language, "Refresh status", "刷新状态"))
            .clicked()
        {
            self.refresh_secret_status();
        }
        if let Some(error) = &self.secret_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return;
        }
        if self.secret_rows.is_empty() {
            ui.label(tr(
                language,
                "No key references to check",
                "没有可检查的密钥引用",
            ));
            return;
        }
        egui::Grid::new("secret-status-grid")
            .striped(true)
            .show(ui, |ui| {
                ui.strong(tr(language, "Provider", "服务商"));
                ui.strong(tr(language, "Source", "来源"));
                ui.strong("OpenCode");
                ui.strong("dsh");
                ui.end_row();
                for row in &self.secret_rows {
                    ui.label(&row.provider_id);
                    ui.label(if row.channel == "env" {
                        tr(language, "Environment", "环境变量")
                    } else {
                        tr(language, "Key file", "密钥文件")
                    });
                    status_badge(
                        ui,
                        status_text(language, row.opencode_ready),
                        status_color(row.opencode_ready),
                    );
                    status_badge(
                        ui,
                        status_text(language, row.dsh_ready),
                        status_color(row.dsh_ready),
                    );
                    ui.end_row();
                }
            });
        ui.small(tr(
            language,
            "Only source availability is shown; secret values are never displayed.",
            "这里只显示来源是否可用，不会显示密钥内容。",
        ));
    }
}
