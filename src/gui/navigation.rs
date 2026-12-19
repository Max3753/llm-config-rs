use super::state::GuiApp;
use super::*;

impl GuiApp {
    pub(crate) fn draw_workspace_summary(&self, ui: &mut egui::Ui) {
        let language = self.language;
        surface_frame(ui).show(ui, |ui| {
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
            ui.add_space(2.0);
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
                        if self.target.is_empty() {
                            tr(language, "none detected", "未检测到")
                        } else {
                            &self.target
                        }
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
            ui.small(format!(
                "{}: {}",
                tr(language, "Manifest path", "配置路径"),
                if self.manifest_path.is_empty() {
                    tr(language, "Choose a manifest to begin", "请选择配置清单开始")
                } else {
                    &self.manifest_path
                }
            ));
        });
    }

    pub(crate) fn draw_provider_list(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.heading(tr(language, "Providers", "服务商"));
            if let Some(manifest) = &self.manifest {
                ui.small(format!("{}", manifest.providers.len()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button("↻")
                    .on_hover_text(tr(language, "Refresh reachability", "刷新可达状态"))
                    .clicked()
                {
                    self.start_reachability_check();
                }
            });
        });
        ui.small(tr(
            language,
            "Select a provider to inspect or edit its configuration.",
            "选择服务商以查看或编辑配置。",
        ));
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
            ui.add_space(12.0);
            surface_frame(ui).show(ui, |ui| {
                ui.heading(tr(language, "Choose a workspace", "选择工作区"));
                ui.label(tr(
                    language,
                    "Load a manifest from the Targets view, or enter a path above.",
                    "请在“目标”视图加载配置清单，或在顶部输入路径。",
                ));
                ui.small(tr(
                    language,
                    "Writing is unavailable until a manifest is loaded or a provider draft is created.",
                    "加载配置清单或创建服务商草稿后，才能写入文件。",
                ));
            });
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
        egui::ScrollArea::vertical()
            .id_salt("provider-list-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut visible_rows = 0;
                for (provider_id, targets, model_count) in &provider_rows {
                    if !self.provider_filter.trim().is_empty()
                        && !provider_id
                            .to_ascii_lowercase()
                            .contains(&self.provider_filter.trim().to_ascii_lowercase())
                    {
                        continue;
                    }
                    visible_rows += 1;
                    let selected = self.selected_provider.as_deref() == Some(provider_id.as_str());
                    let (reachability_label, reachability_color) =
                        self.reachability_label(provider_id);
                    egui::Frame::none()
                        .fill(if selected {
                            egui::Color32::from_rgb(31, 61, 65)
                        } else {
                            egui::Color32::from_rgb(27, 30, 35)
                        })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if selected {
                                egui::Color32::from_rgb(76, 174, 166)
                            } else {
                                egui::Color32::from_rgb(38, 44, 51)
                            },
                        ))
                        .inner_margin(egui::Margin::symmetric(8.0, 7.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(
                                        selected,
                                        egui::RichText::new(provider_id).strong(),
                                    )
                                    .clicked()
                                {
                                    self.select_provider(provider_id.clone());
                                }
                                status_badge(ui, reachability_label, reachability_color);
                            });
                            ui.small(format!(
                                "{}  |  {} {}",
                                targets,
                                model_count,
                                tr(language, "models", "个模型")
                            ));
                        });
                    ui.separator();
                }
                if visible_rows == 0 {
                    surface_frame(ui).show(ui, |ui| {
                        ui.label(tr(
                            language,
                            "No providers match this filter.",
                            "没有服务商匹配当前筛选条件。",
                        ));
                    });
                }
            });
    }

    pub(crate) fn draw_provider_matrix(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        let filter = self.provider_filter.trim().to_ascii_lowercase();
        let provider_rows = self
            .manifest
            .as_ref()
            .map(|manifest| {
                manifest
                    .providers
                    .iter()
                    .filter(|(id, _)| {
                        filter.is_empty() || id.to_ascii_lowercase().contains(&filter)
                    })
                    .map(|(id, provider)| {
                        (
                            id.clone(),
                            provider.targets.join(", "),
                            provider.models.len(),
                            provider
                                .api
                                .map(ApiKind::as_str)
                                .or_else(|| provider.preset.as_deref())
                                .unwrap_or("not specified")
                                .to_string(),
                            provider.base_url.is_some() || !provider.base_url_by_target.is_empty(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        ui.horizontal_wrapped(|ui| {
            ui.heading(tr(language, "Providers", "服务商"));
            ui.add(
                egui::TextEdit::singleline(&mut self.provider_filter)
                    .desired_width(220.0)
                    .hint_text(tr(language, "Filter providers", "筛选服务商")),
            );
        });
        ui.add_space(5.0);
        ui.small(tr(
            language,
            "Select a card, then use the toolbar to edit or duplicate it.",
            "选择卡片后，使用上方工具栏编辑或复制。",
        ));
        ui.add_space(6.0);
        if provider_rows.is_empty() {
            surface_frame(ui).show(ui, |ui| {
                ui.label(tr(
                    language,
                    "No providers match this filter.",
                    "没有服务商匹配当前筛选条件。",
                ));
            });
            return;
        }

        let model_count = provider_rows
            .iter()
            .map(|(_, _, count, _, _)| *count)
            .sum::<usize>();
        let target_count = Self::manifest_target_count(self.manifest.as_ref());
        let accepted_count = self
            .reachability
            .values()
            .flatten()
            .filter(|result| result.key_accepted == Some(true))
            .count();
        ui.columns(3, |columns| {
            metric_tile(
                &mut columns[0],
                tr(language, "Providers", "服务商"),
                provider_rows.len().to_string(),
                tr(language, "configured entries", "个配置项"),
            );
            metric_tile(
                &mut columns[1],
                tr(language, "Models", "模型"),
                model_count.to_string(),
                tr(language, "available in manifest", "配置清单中的模型"),
            );
            metric_tile(
                &mut columns[2],
                tr(language, "Live checks", "在线检查"),
                if self.reachability_pending {
                    tr(language, "…", "…").to_string()
                } else {
                    accepted_count.to_string()
                },
                if self.reachability_pending {
                    tr(language, "checking now", "正在检查").to_string()
                } else {
                    format!(
                        "{} {}",
                        target_count,
                        tr(language, "targets covered", "个目标")
                    )
                },
            );
        });
        ui.add_space(10.0);

        let column_count = if ui.available_width() >= 1080.0 {
            3
        } else if ui.available_width() >= 700.0 {
            2
        } else {
            1
        };
        ui.columns(column_count, |columns| {
            for (index, (provider_id, targets, model_count, api, has_endpoint)) in
                provider_rows.iter().enumerate()
            {
                let column = index % column_count;
                let selected = self.selected_provider.as_deref() == Some(provider_id.as_str());
                let (reachability_label, reachability_color) = self.reachability_label(provider_id);
                let column_width = columns[column].available_width();
                columns[column].set_min_width(column_width);
                egui::Frame::none()
                    .fill(if selected {
                        egui::Color32::from_rgb(31, 61, 65)
                    } else {
                        egui::Color32::from_rgb(29, 34, 41)
                    })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if selected {
                            egui::Color32::from_rgb(76, 174, 166)
                        } else {
                            egui::Color32::from_rgb(51, 61, 70)
                        },
                    ))
                    .inner_margin(egui::Margin::symmetric(12.0, 11.0))
                    .show(&mut columns[column], |ui| {
                        if ui
                            .selectable_label(
                                selected,
                                egui::RichText::new(provider_id).size(17.0).strong(),
                            )
                            .clicked()
                        {
                            self.select_provider(provider_id.clone());
                        }
                        ui.horizontal_wrapped(|ui| {
                            status_badge(ui, reachability_label, reachability_color);
                            status_badge(
                                ui,
                                api,
                                if api.contains("preset") {
                                    egui::Color32::LIGHT_BLUE
                                } else {
                                    egui::Color32::LIGHT_GREEN
                                },
                            );
                        });
                        ui.add_space(6.0);
                        ui.small(format!("{}: {}", tr(language, "Targets", "目标"), targets));
                        ui.small(format!(
                            "{}: {}",
                            tr(language, "Models", "模型"),
                            model_count
                        ));
                        ui.small(format!(
                            "{}: {}",
                            tr(language, "Endpoint", "服务地址"),
                            if *has_endpoint {
                                tr(language, "Configured", "已配置")
                            } else {
                                tr(language, "Target supplied", "由目标提供")
                            }
                        ));
                    });
                if (index + 1) % column_count != 0 {
                    columns[column].add_space(8.0);
                }
            }
        });
    }

    fn manifest_target_count(manifest: Option<&Manifest>) -> usize {
        manifest
            .map(|manifest| {
                manifest
                    .providers
                    .values()
                    .flat_map(|provider| provider.targets.iter())
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
            })
            .unwrap_or_default()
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
        let accepted = results
            .iter()
            .filter(|result| result.key_accepted == Some(true))
            .count();
        let rejected = results
            .iter()
            .filter(|result| result.key_accepted == Some(false))
            .count();
        if accepted > 0 && rejected > 0 {
            return (
                tr(self.language, "Mixed key status", "密钥状态不一致"),
                egui::Color32::YELLOW,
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
        if accepted > 0 {
            return (
                tr(self.language, "Key accepted", "密钥可用"),
                egui::Color32::LIGHT_GREEN,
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
}
