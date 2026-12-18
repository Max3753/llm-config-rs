use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_local_config_paths(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Local configuration files", "本地配置文件"));
        ui.label(tr(
            language,
            "Select a manifest and a target file for inspection.",
            "选择配置清单和目标文件进行检查。",
        ));
        if ui
            .button(tr(language, "Refresh local paths", "刷新本地路径"))
            .clicked()
        {
            self.refresh_doctor();
        }
        ui.small(tr(
            language,
            "Selecting a path only changes the read-only preview target.",
            "选择路径只会改变只读预览目标。",
        ));
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr(language, "Current preview", "当前预览"));
            status_badge(ui, &self.target, egui::Color32::LIGHT_BLUE);
            if self.config_path.trim().is_empty() {
                ui.label(tr(language, "No file selected", "未选择文件"));
            } else {
                ui.label(&self.config_path);
            }
        });

        let mut selected_path = None;
        for target in ["opencode", "dsh", "codex"] {
            ui.collapsing(target, |ui| {
                let paths = self.doctor_report.target_paths(target).to_vec();
                if paths.is_empty() {
                    ui.label(tr(language, "Not found", "未找到"));
                }
                for path in paths {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(path.display().to_string());
                        if self.target == target && self.config_path == path.display().to_string() {
                            status_badge(
                                ui,
                                tr(language, "Selected", "已选择"),
                                egui::Color32::LIGHT_GREEN,
                            );
                        }
                        if ui
                            .button(tr(language, "Use for preview", "用于预览"))
                            .clicked()
                        {
                            selected_path = Some((target.to_string(), path.display().to_string()));
                        }
                    });
                }
            });
        }
        if let Some((target, path)) = selected_path {
            self.select_target_config(target, Some(path));
        }

        ui.separator();
        ui.heading(tr(language, "Manifest candidates", "配置清单候选路径"));
        let mut selected_manifest = None;
        if self.doctor_report.manifest_paths.is_empty() {
            ui.small(tr(language, "No candidates found", "未找到候选路径"));
        }
        for path in self.doctor_report.manifest_paths.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(path.display().to_string());
                if self.manifest_path == path.display().to_string() {
                    status_badge(
                        ui,
                        tr(language, "Current", "当前"),
                        egui::Color32::LIGHT_GREEN,
                    );
                }
                if ui.button(tr(language, "Load", "加载")).clicked() {
                    selected_manifest = Some(path.display().to_string());
                }
            });
        }
        if let Some(path) = selected_manifest {
            self.manifest_path = path;
            self.reload_manifest();
        }
        if let Some(path) = &self.doctor_report.keys_dir {
            ui.small(format!(
                "{}: {}",
                tr(language, "Key directory", "密钥目录"),
                path.display()
            ));
        }
    }
}
