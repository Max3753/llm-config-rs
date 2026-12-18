use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_workspace_summary(&self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal(|ui| {
            ui.heading(tr(language, "Workspace", "工作区"));
            ui.label(
                egui::RichText::new(tr(
                    language,
                    "local configuration control center",
                    "本地配置控制中心",
                ))
                .weak(),
            );
        });
        ui.horizontal_wrapped(|ui| {
            if self.load_error.is_some() {
                status_badge(
                    ui,
                    tr(language, "Manifest error", "配置错误"),
                    egui::Color32::LIGHT_RED,
                );
            } else if self.manifest.is_some() {
                status_badge(
                    ui,
                    tr(language, "Manifest loaded", "配置已加载"),
                    egui::Color32::LIGHT_GREEN,
                );
            } else {
                status_badge(
                    ui,
                    tr(language, "No manifest", "未加载配置"),
                    egui::Color32::GRAY,
                );
            }
            if let Some(manifest) = &self.manifest {
                status_badge(
                    ui,
                    format!(
                        "{} {}",
                        manifest.providers.len(),
                        tr(language, "providers", "个服务商")
                    ),
                    egui::Color32::LIGHT_BLUE,
                );
            }
            status_badge(
                ui,
                format!(
                    "{}: {}",
                    tr(language, "Preview target", "预览目标"),
                    self.target
                ),
                egui::Color32::LIGHT_BLUE,
            );
            if self.reachability_pending {
                status_badge(
                    ui,
                    tr(language, "Checking endpoints", "正在检测地址"),
                    egui::Color32::GRAY,
                );
            } else if self.reachability_error.is_some() {
                status_badge(
                    ui,
                    tr(language, "Endpoint check failed", "地址检测失败"),
                    egui::Color32::LIGHT_RED,
                );
            } else if !self.reachability.is_empty() {
                status_badge(
                    ui,
                    tr(language, "Endpoint check ready", "地址检测完成"),
                    egui::Color32::LIGHT_GREEN,
                );
            }
            if self.manifest_dirty {
                status_badge(
                    ui,
                    tr(language, "Draft changes", "有草稿修改"),
                    egui::Color32::YELLOW,
                );
            }
        });
        ui.add_space(2.0);
        ui.small(format!(
            "{}: {}",
            tr(language, "Manifest path", "配置路径"),
            if self.manifest_path.is_empty() {
                tr(language, "Choose a manifest to begin", "请选择配置清单开始")
            } else {
                &self.manifest_path
            }
        ));
    }

    pub(crate) fn draw_provider_list(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal_wrapped(|ui| {
            ui.heading(tr(language, "Providers", "服务商"));
            if let Some(manifest) = &self.manifest {
                ui.small(format!("{}", manifest.providers.len()));
            }
            if ui
                .add_enabled(
                    self.manifest.is_some(),
                    egui::Button::new("+")
                        .min_size(egui::vec2(28.0, 28.0))
                        .fill(egui::Color32::from_rgb(35, 92, 96)),
                )
                .on_hover_text(tr(language, "New provider", "新增服务商"))
                .clicked()
            {
                self.start_new_provider();
            }
            if ui
                .button("↻")
                .on_hover_text(tr(language, "Refresh reachability", "刷新可达状态"))
                .clicked()
            {
                self.start_reachability_check();
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.provider_filter).hint_text(tr(
                language,
                "Filter providers",
                "筛选服务商",
            )),
        );
        if let Some(error) = &self.reachability_error {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                tr(language, "Diagnostics unavailable", "诊断不可用"),
            );
            ui.small(error);
        }
        let Some(manifest) = self.manifest.as_ref() else {
            ui.add_space(8.0);
            ui.heading(tr(language, "Choose a workspace", "选择工作区"));
            ui.label(tr(
                language,
                "Load a manifest from the Targets view, or enter a path above.",
                "请在“目标”视图加载配置清单，或在顶部输入路径。",
            ));
            if ui
                .button(tr(language, "Open Targets", "打开目标视图"))
                .clicked()
            {
                self.active_view = WorkspaceView::Targets;
            }
            return;
        };
        let provider_rows = manifest
            .providers
            .iter()
            .map(|(id, provider)| {
                (
                    id.clone(),
                    provider.targets.join(", "),
                    provider.models.len(),
                )
            })
            .collect::<Vec<_>>();
        ui.small(format!(
            "{} {}",
            provider_rows.len(),
            tr(language, "providers", "个服务商")
        ));
        for (provider_id, targets, model_count) in provider_rows {
            if !self.provider_filter.trim().is_empty()
                && !provider_id
                    .to_ascii_lowercase()
                    .contains(&self.provider_filter.trim().to_ascii_lowercase())
            {
                continue;
            }
            let selected = self.selected_provider.as_deref() == Some(provider_id.as_str());
            let (reachability_label, reachability_color) = self.reachability_label(&provider_id);
            egui::Frame::none()
                .fill(if selected {
                    egui::Color32::from_rgb(31, 61, 65)
                } else {
                    egui::Color32::from_rgb(27, 30, 35)
                })
                .inner_margin(egui::Margin::symmetric(8.0, 7.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(selected, egui::RichText::new(&provider_id).strong())
                            .clicked()
                        {
                            self.selected_provider = Some(provider_id.clone());
                        }
                        status_badge(ui, reachability_label, reachability_color);
                    });
                    ui.small(format!(
                        "{} · {} {}",
                        targets,
                        model_count,
                        tr(language, "models", "个模型")
                    ));
                });
            ui.separator();
        }
    }

    pub(crate) fn reachability_label(&self, provider_id: &str) -> (&'static str, egui::Color32) {
        if self.reachability_pending {
            return (
                tr(self.language, "Checking…", "检测中…"),
                egui::Color32::GRAY,
            );
        }
        if self.reachability_error.is_some() {
            return (
                tr(self.language, "Check failed", "检测失败"),
                egui::Color32::LIGHT_RED,
            );
        }
        let Some(results) = self.reachability.get(provider_id) else {
            return (
                tr(self.language, "No result", "无结果"),
                egui::Color32::GRAY,
            );
        };
        if results
            .iter()
            .all(|result| result.status == crate::probe::ProbeStatus::Unsupported)
        {
            return (
                tr(self.language, "Preset / skipped", "预设 / 已跳过"),
                egui::Color32::LIGHT_BLUE,
            );
        }
        if results
            .iter()
            .any(|result| result.status == crate::probe::ProbeStatus::BadKey)
        {
            return (
                tr(self.language, "Key rejected", "密钥被拒绝"),
                egui::Color32::LIGHT_RED,
            );
        }
        let reachable = results
            .iter()
            .filter(|result| result.reachable == Some(true))
            .count();
        let unreachable = results
            .iter()
            .filter(|result| result.reachable == Some(false))
            .count();
        if reachable > 0 && unreachable > 0 {
            (
                tr(self.language, "Partial", "部分可达"),
                egui::Color32::YELLOW,
            )
        } else if reachable > 0 {
            (
                tr(self.language, "Reachable", "可达"),
                egui::Color32::LIGHT_GREEN,
            )
        } else if unreachable > 0 {
            (
                tr(self.language, "Unreachable", "不可达"),
                egui::Color32::LIGHT_RED,
            )
        } else if results
            .iter()
            .all(|result| result.status == crate::probe::ProbeStatus::MissingKey)
        {
            (
                tr(self.language, "Key unavailable", "密钥不可用"),
                egui::Color32::YELLOW,
            )
        } else if results
            .iter()
            .any(|result| result.status == crate::probe::ProbeStatus::InvalidEndpoint)
        {
            (
                tr(self.language, "Invalid endpoint", "地址无效"),
                egui::Color32::YELLOW,
            )
        } else {
            (tr(self.language, "Unknown", "未知"), egui::Color32::YELLOW)
        }
    }

    pub(crate) fn draw_provider_details(&self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal(|ui| {
            ui.heading(tr(language, "Provider details", "服务商详情"));
            if let Some(provider_id) = &self.selected_provider {
                ui.label(egui::RichText::new(provider_id).monospace().weak());
            }
        });
        let Some(manifest) = self.manifest.as_ref() else {
            ui.label(tr(language, "No manifest loaded", "尚未加载配置"));
            return;
        };
        let Some(provider_id) = self.selected_provider.as_deref() else {
            ui.label(tr(language, "Select a provider", "请先选择服务商"));
            return;
        };
        let Some(provider) = manifest.providers.get(provider_id) else {
            ui.label(tr(
                language,
                "Provider is no longer available",
                "服务商已不可用",
            ));
            return;
        };
        ui.horizontal(|ui| {
            ui.strong(provider_id);
            let (label, color) = self.reachability_label(provider_id);
            status_badge(ui, label, color);
            if provider.preset.is_some() {
                status_badge(
                    ui,
                    tr(language, "Target preset", "目标预设"),
                    egui::Color32::LIGHT_BLUE,
                );
            }
        });
        egui::Grid::new("provider-details-grid")
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                ui.strong(tr(language, "API", "API"));
                ui.label(
                    provider
                        .api
                        .map(ApiKind::as_str)
                        .or_else(|| provider.preset.as_deref())
                        .unwrap_or("not specified"),
                );
                ui.end_row();
                ui.strong(tr(language, "Base URL", "服务地址"));
                ui.label(provider.base_url.as_deref().unwrap_or(tr(
                    language,
                    "Provided by target preset",
                    "由目标预设提供",
                )));
                ui.end_row();
                ui.strong(tr(language, "Key reference", "密钥引用"));
                ui.label(&provider.key);
                ui.end_row();
                ui.strong(tr(language, "Targets", "目标"));
                ui.label(provider.targets.join(", "));
                ui.end_row();
            });
        ui.collapsing(
            format!(
                "{} ({})",
                tr(language, "Models", "模型"),
                provider.models.len()
            ),
            |ui| {
                if provider.models.is_empty() {
                    ui.label(tr(language, "No models declared", "未声明模型"));
                } else {
                    for model in &provider.models {
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(&model.id);
                            if model.name != model.id {
                                ui.label(format!("— {}", model.name));
                            }
                        });
                    }
                }
            },
        );
    }
}
