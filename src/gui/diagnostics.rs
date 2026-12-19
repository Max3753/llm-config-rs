use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_secret_status(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal(|ui| {
            ui.heading(tr(language, "Key reference status", "密钥引用状态"));
            ui.label(
                egui::RichText::new(tr(
                    language,
                    "Availability only. Secret values never leave the local source.",
                    "只显示来源状态，密钥值不会离开本地来源。",
                ))
                .weak(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr(language, "Refresh status", "刷新状态"))
                    .clicked()
                {
                    self.refresh_secret_status();
                }
            });
        });
        if let Some(error) = &self.secret_error {
            surface_frame(ui).show(ui, |ui| {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            });
            return;
        }
        if self.secret_rows.is_empty() {
            surface_frame(ui).show(ui, |ui| {
                ui.label(tr(
                    language,
                    "No key references to check",
                    "没有可检查的密钥引用",
                ));
            });
            return;
        }
        surface_frame(ui).show(ui, |ui| {
            egui::Grid::new("secret-status-grid")
                .striped(true)
                .show(ui, |ui| {
                    ui.strong(tr(language, "Provider", "服务商"));
                    ui.strong(tr(language, "Target references", "目标密钥引用"));
                    ui.strong("OpenCode");
                    ui.strong("dsh");
                    ui.strong("Codex");
                    ui.end_row();
                    for row in &self.secret_rows {
                        ui.label(&row.provider_id);
                        ui.vertical(|ui| {
                            for (target, reference) in &row.target_references {
                                ui.small(format!("{target}: {reference}"));
                            }
                        });
                        status_badge(
                            ui,
                            status_text(language, row.target_ready.get("opencode").copied()),
                            status_color(row.target_ready.get("opencode").copied()),
                        );
                        status_badge(
                            ui,
                            status_text(language, row.target_ready.get("dsh").copied()),
                            status_color(row.target_ready.get("dsh").copied()),
                        );
                        status_badge(
                            ui,
                            status_text(language, row.target_ready.get("codex").copied()),
                            status_color(row.target_ready.get("codex").copied()),
                        );
                        ui.end_row();
                    }
                });
        });
        ui.small(tr(
            language,
            "Only source availability is shown; secret values are never displayed.",
            "这里只显示来源是否可用，不会显示密钥内容。",
        ));
    }
}
