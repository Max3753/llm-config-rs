use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_local_config_paths(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal(|ui| {
            ui.heading(tr(language, "Local configuration files", "本地配置文件"));
            ui.label(
                egui::RichText::new(tr(
                    language,
                    "Discovery and target selection",
                    "发现与目标选择",
                ))
                .weak(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr(language, "Refresh local paths", "刷新本地路径"))
                    .clicked()
                {
                    self.refresh_doctor();
                }
            });
        });
        ui.small(tr(
            language,
            "Choose a manifest and target file. Preview and apply remain separate actions.",
            "选择配置清单和目标文件。预览与应用保持为两个独立动作。",
        ));
        if self.manifest.is_none() {
            ui.separator();
            self.draw_first_run_import(ui);
        }
        ui.small(tr(
            language,
            "Selecting a path changes the target used by the plan preview.",
            "选择路径会改变计划预览使用的目标。",
        ));
        surface_frame(ui).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(tr(language, "Current preview", "当前预览"));
                status_badge(ui, &self.target, egui::Color32::LIGHT_BLUE);
                if self.config_path.trim().is_empty() {
                    ui.label(tr(language, "No file selected", "未选择文件"));
                } else {
                    ui.monospace(&self.config_path);
                }
            });
        });

        let mut selected_path = None;
        let detected_targets = ["opencode", "dsh", "codex"]
            .into_iter()
            .filter(|target| self.doctor_report.target_detected(target))
            .collect::<Vec<_>>();
        for target in detected_targets {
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
        if !self
            .doctor_report
            .detected_targets
            .iter()
            .any(|target| matches!(target.as_str(), "opencode" | "dsh" | "codex"))
        {
            surface_frame(ui).show(ui, |ui| {
                ui.label(tr(
                    language,
                    "No supported coding agent was detected. You can still load a manifest or create a provider manually.",
                    "未检测到支持的 Coding Agent。你仍然可以加载配置清单或手动创建服务商。",
                ));
            });
        }
        if let Some((target, path)) = selected_path {
            self.select_target_config(target, Some(path));
        }

        ui.add_space(12.0);
        section_title(
            ui,
            tr(language, "Manifest candidates", "配置清单候选路径"),
            tr(language, "Load an existing manifest", "加载已有配置清单"),
        );
        let mut selected_manifest = None;
        if self.doctor_report.manifest_paths.is_empty() {
            ui.small(tr(language, "No candidates found", "未找到候选路径"));
        }
        for path in self.doctor_report.manifest_paths.clone() {
            surface_frame(ui).show(ui, |ui| {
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

    fn draw_first_run_import(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal_wrapped(|ui| {
            ui.heading(tr(
                language,
                "First-run workspace setup",
                "首次启动工作区设置",
            ));
            ui.label(
                egui::RichText::new(tr(
                    language,
                    "Review first, write once",
                    "先审阅，再一次性写入",
                ))
                .weak(),
            );
            if ui
                .button(tr(language, "Rescan and reprocess", "重新扫描并重新处理"))
                .clicked()
            {
                self.refresh_doctor();
            }
        });
        ui.label(tr(
            language,
            "The scan is read-only. Existing tool configuration is used to prepare a manifest preview.",
            "扫描只读。程序会根据现有工具配置准备配置清单预览。",
        ));

        let mut generate_clicked = false;
        let mut confirm_target_id = None;
        let mut keep_first_id = None;
        let mut skip_provider_id = None;
        if ui.available_width() >= 900.0 {
            ui.columns(2, |columns| {
                egui::ScrollArea::vertical()
                    .id_salt("first-run-import-left")
                    .max_height(620.0)
                    .auto_shrink([false, true])
                    .show(&mut columns[0], |ui| {
                        self.draw_import_sources_and_entries(
                            ui,
                            &mut confirm_target_id,
                            &mut keep_first_id,
                            &mut skip_provider_id,
                        );
                    });
                egui::ScrollArea::vertical()
                    .id_salt("first-run-import-right")
                    .max_height(620.0)
                    .auto_shrink([false, true])
                    .show(&mut columns[1], |ui| {
                        self.draw_import_result_panel(ui, &mut generate_clicked);
                    });
            });
        } else {
            self.draw_import_sources_and_entries(
                ui,
                &mut confirm_target_id,
                &mut keep_first_id,
                &mut skip_provider_id,
            );
            self.draw_import_result_panel(ui, &mut generate_clicked);
        }
        if let Some(id) = confirm_target_id {
            self.confirm_import_target_mapping(&id);
        }
        if let Some(id) = keep_first_id {
            self.keep_first_import_source(&id);
        }
        if let Some(id) = skip_provider_id {
            self.skip_import_provider(&id);
        }
        if let Some(message) = &self.import_message {
            ui.colored_label(
                if is_error_message(message) {
                    egui::Color32::LIGHT_RED
                } else {
                    egui::Color32::LIGHT_GREEN
                },
                message,
            );
        }
        if generate_clicked {
            self.generate_import_manifest();
        }
    }

    fn draw_import_sources_and_entries(
        &self,
        ui: &mut egui::Ui,
        confirm_target_id: &mut Option<String>,
        keep_first_id: &mut Option<String>,
        skip_provider_id: &mut Option<String>,
    ) {
        let language = self.language;
        surface_frame(ui).show(ui, |ui| {
            ui.strong(tr(
                language,
                "Detected coding tools",
                "检测到的 Coding 工具",
            ));
            for (target, name) in [("opencode", "OpenCode"), ("dsh", "DSH"), ("codex", "Codex")]
                .into_iter()
                .filter(|(target, _)| self.doctor_report.target_detected(target))
            {
                let paths = self.doctor_report.target_paths(target);
                ui.horizontal_wrapped(|ui| {
                    status_badge(
                        ui,
                        if paths.is_empty() {
                            tr(language, "Not found", "未找到")
                        } else {
                            tr(language, "Found", "已找到")
                        },
                        if paths.is_empty() {
                            egui::Color32::GRAY
                        } else {
                            egui::Color32::LIGHT_GREEN
                        },
                    );
                    ui.label(name);
                    if !paths.is_empty() {
                        ui.small(format!(
                            "({} {})",
                            paths.len(),
                            tr(language, "file(s)", "个文件")
                        ));
                    }
                });
            }
            if !self
                .doctor_report
                .detected_targets
                .iter()
                .any(|target| matches!(target.as_str(), "opencode" | "dsh" | "codex"))
            {
                ui.small(tr(
                    language,
                    "No supported coding agent was detected.",
                    "未检测到支持的 Coding Agent。",
                ));
            }
        });

        ui.add_space(10.0);
        ui.strong(tr(language, "Provider import preview", "服务商导入预览"));
        let Some(preview) = self.import_preview.as_ref() else {
            ui.label(tr(
                language,
                "No import preview available.",
                "暂无导入预览。",
            ));
            return;
        };
        if preview.sources.is_empty() {
            ui.label(tr(
                language,
                "No supported local tool configuration was found. You can load a manifest or create providers manually.",
                "未找到支持的本地工具配置。你可以加载已有配置清单，或手动创建服务商。",
            ));
            return;
        }
        ui.small(format!(
            "{}: {}",
            tr(language, "Sources", "来源"),
            preview.sources.join("; ")
        ));
        if preview.entries.is_empty() {
            ui.label(tr(
                language,
                "No importable providers were found.",
                "未找到可导入的服务商。",
            ));
        }
        for entry in &preview.entries {
            surface_frame(ui).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&entry.id);
                    status_badge(
                        ui,
                        format!(
                            "{} {}",
                            entry.provider.targets.join(", "),
                            tr(language, "target(s)", "个目标")
                        ),
                        egui::Color32::LIGHT_BLUE,
                    );
                    if !entry.conflicts.is_empty() {
                        status_badge(
                            ui,
                            tr(language, "Blocking conflict", "存在阻断冲突"),
                            egui::Color32::LIGHT_RED,
                        );
                    } else if entry.provider.targets.len() > 1 && !entry.target_confirmed {
                        status_badge(
                            ui,
                            tr(language, "Needs target confirmation", "需要确认目标映射"),
                            egui::Color32::YELLOW,
                        );
                    } else {
                        status_badge(
                            ui,
                            tr(language, "Ready", "可生成"),
                            egui::Color32::LIGHT_GREEN,
                        );
                    }
                    if entry.provider.targets.len() > 1 && entry.target_confirmed {
                        status_badge(
                            ui,
                            tr(language, "Target mapping confirmed", "目标映射已确认"),
                            egui::Color32::LIGHT_GREEN,
                        );
                    }
                });
                ui.small(format!(
                    "{}: {}  |  {}: {}",
                    tr(language, "Source", "来源"),
                    entry.sources.join(", "),
                    tr(language, "Models", "模型"),
                    entry.provider.models.len()
                ));
                for target in &entry.provider.targets {
                    ui.small(format!(
                        "{} {}: {}  |  {}: {}",
                        tr(language, "Target", "目标"),
                        target,
                        tr(language, "Key", "密钥引用"),
                        entry.provider.key_for_target(target),
                        tr(language, "Base URL", "服务地址")
                    ));
                    if let Some(url) = entry.provider.base_url_for_target(target) {
                        ui.small(format!("  {url}"));
                    }
                }
                if let Some(api) = entry.provider.api {
                    ui.small(format!("API: {}", api.as_str()));
                } else if let Some(preset) = &entry.provider.preset {
                    ui.small(format!("Preset: {preset}"));
                }
                for note in &entry.notes {
                    ui.colored_label(egui::Color32::YELLOW, format!("Warning: {note}"));
                }
                for conflict in &entry.conflicts {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        format!("{}: {conflict}", tr(language, "Conflict", "冲突")),
                    );
                }
                if entry.provider.targets.len() > 1 && !entry.target_confirmed {
                    if ui
                        .button(tr(
                            language,
                            "Confirm target mapping",
                            "一键确认按目标配置",
                        ))
                        .clicked()
                    {
                        *confirm_target_id = Some(entry.id.clone());
                    }
                    ui.small(tr(
                        language,
                        "Each target keeps its own key reference and endpoint.",
                        "每个目标将保留自己的密钥引用和服务地址。",
                    ));
                }
                if !entry.conflicts.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(tr(language, "Keep first source", "保留首个来源"))
                            .clicked()
                        {
                            *keep_first_id = Some(entry.id.clone());
                        }
                        if ui
                            .button(tr(language, "Skip provider", "跳过此服务商"))
                            .clicked()
                        {
                            *skip_provider_id = Some(entry.id.clone());
                        }
                    });
                    ui.small(tr(
                        language,
                        "Keeping the first source is explicit and only changes the new manifest preview.",
                        "保留首个来源需要明确点击，只会修改新的配置清单预览。",
                    ));
                }
            });
        }
    }

    fn draw_import_result_panel(&mut self, ui: &mut egui::Ui, generate_clicked: &mut bool) {
        let language = self.language;
        let Some(preview) = self.import_preview.as_ref() else {
            return;
        };
        let issues = preview.issues();
        let blocking_count = issues.iter().filter(|issue| issue.blocking).count();
        let information_count = issues.iter().filter(|issue| !issue.blocking).count();

        surface_frame(ui).show(ui, |ui| {
            ui.strong(tr(language, "Processing result", "处理结果"));
            ui.small(format!(
                "{}  |  {}: {}  |  {}: {}",
                if blocking_count == 0 {
                    tr(language, "No blocking issues", "没有阻断问题")
                } else {
                    tr(language, "Blocking issues remain", "仍有阻断问题")
                },
                tr(language, "Blocking", "阻断问题"),
                blocking_count,
                tr(language, "Information", "说明"),
                information_count
            ));
            if blocking_count > 0 {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!(
                        "{}: {}",
                        tr(language, "Generation blocked", "生成被阻断"),
                        blocking_count
                    ),
                );
            }
        });

        for warning in &preview.warnings {
            ui.colored_label(
                egui::Color32::YELLOW,
                format!("{}: {warning}", tr(language, "Information", "说明")),
            );
        }
        for error in &preview.blocking_errors {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                format!("{}: {error}", tr(language, "Import error", "导入错误")),
            );
        }
        for error in &preview.validation_errors {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                format!(
                    "{}: {error}",
                    tr(language, "Manifest validation", "配置清单校验")
                ),
            );
        }
        let blocking_issues = issues
            .iter()
            .filter(|issue| issue.blocking)
            .collect::<Vec<_>>();
        if !blocking_issues.is_empty() {
            ui.collapsing(
                tr(language, "Blocking issue details", "阻断问题详情"),
                |ui| {
                    for issue in blocking_issues {
                        let owner = issue
                            .provider_id
                            .as_deref()
                            .map(|id| format!("{id}: "))
                            .unwrap_or_default();
                        ui.colored_label(
                            egui::Color32::LIGHT_RED,
                            format!("{owner}{}", issue.message),
                        );
                    }
                },
            );
        }

        ui.separator();
        ui.strong(tr(language, "Generate manifest", "生成配置清单"));
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(language, "Generate to", "生成位置"));
            ui.add(
                egui::TextEdit::singleline(&mut self.import_output_path)
                    .desired_width(260.0)
                    .hint_text(tr(language, "Explicit manifest path", "明确的配置清单路径")),
            );
            if ui
                .button(tr(language, "Browse...", "浏览…"))
                .on_hover_text(tr(
                    language,
                    "Choose a file in Explorer",
                    "通过资源管理器选择文件",
                ))
                .clicked()
            {
                if let Some(path) = choose_manifest_save_path(&self.import_output_path) {
                    self.import_output_path = path;
                    self.import_confirm_write = false;
                }
            }
        });
        ui.collapsing(
            tr(language, "Final manifest preview", "最终配置清单预览"),
            |ui| match preview.manifest.to_yaml() {
                Ok(yaml) => {
                    ui.monospace(yaml);
                }
                Err(error) => {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        format!("{}: {error}", tr(language, "Preview failed", "预览失败")),
                    );
                }
            },
        );
        ui.checkbox(
            &mut self.import_confirm_write,
            tr(
                language,
                "I confirm generating and loading this manifest",
                "我确认生成并加载此配置清单",
            ),
        );
        *generate_clicked = ui
            .add_enabled(
                preview.is_ready() && self.import_confirm_write,
                egui::Button::new(tr(
                    language,
                    "Generate and load manifest",
                    "生成并加载配置清单",
                )),
            )
            .clicked();
        if !preview.is_ready() {
            ui.small(tr(
                language,
                "Generation is disabled until all imported providers are valid and conflict-free.",
                "所有导入服务商通过校验且没有冲突后，才能生成。",
            ));
        } else if !self.import_confirm_write {
            ui.small(tr(
                language,
                "Check the confirmation box to enable generation.",
                "勾选确认框后才能启用生成。",
            ));
        }
    }
}
