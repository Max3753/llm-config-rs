use super::state::GuiApp;
use super::state::ModelDraft;
use super::*;

impl GuiApp {
    pub(crate) fn draw_editor(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(
            language,
            "Provider editor · draft only",
            "服务商编辑 · 仅修改草稿",
        ));
        if self.editor.is_none() {
            let can_edit = self.selected_provider.is_some();
            if ui
                .add_enabled(
                    can_edit,
                    egui::Button::new(tr(language, "Edit selected provider", "编辑所选服务商")),
                )
                .clicked()
            {
                self.start_edit_provider();
            }
            ui.small(tr(
                language,
                "Changes stay in memory until you write the manifest below.",
                "修改只保留在内存中，直到下方明确写入配置清单。",
            ));
            return;
        }

        let mut fetch_clicked = false;
        let mut add_fetched_clicked = false;
        let mut apply_clicked = false;
        let mut cancel_clicked = false;
        {
            let draft = self.editor.as_mut().expect("editor was checked above");
            ui.horizontal(|ui| {
                ui.label(tr(language, "Provider ID", "服务商标识"));
                ui.text_edit_singleline(&mut draft.id);
            });
            ui.horizontal(|ui| {
                ui.label(tr(language, "Provider mode", "服务商模式"));
                let mut preset = draft.preset.clone();
                egui::ComboBox::from_id_salt("editor-provider-mode")
                    .selected_text(match preset.as_deref() {
                        Some("dsh") => "dsh preset",
                        _ => tr(language, "Standard provider", "标准服务商"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut preset,
                            None,
                            tr(language, "Standard provider", "标准服务商"),
                        );
                        ui.selectable_value(&mut preset, Some("dsh".to_string()), "dsh preset");
                    });
                if preset != draft.preset {
                    draft.preset = preset;
                    if draft.preset.is_some() {
                        draft.targets = vec!["dsh".to_string()];
                    } else if draft.targets.is_empty() || draft.targets == ["dsh"] {
                        draft.targets = vec!["opencode".to_string()];
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr(language, "Key reference", "密钥引用"));
                egui::ComboBox::from_id_salt("editor-key-channel")
                    .selected_text(match draft.key_channel {
                        KeyChannel::Environment => tr(language, "Environment variable", "环境变量"),
                        KeyChannel::File => tr(language, "Key file", "密钥文件"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut draft.key_channel,
                            KeyChannel::Environment,
                            tr(language, "Environment variable", "环境变量"),
                        );
                        ui.selectable_value(
                            &mut draft.key_channel,
                            KeyChannel::File,
                            tr(language, "Key file", "密钥文件"),
                        );
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut draft.key_name).hint_text(tr(
                        language,
                        "Reference name",
                        "引用名称",
                    )),
                );
            });
            let is_preset = draft.preset.is_some();
            if let Some(preset) = draft.preset.as_deref() {
                ui.horizontal(|ui| {
                    status_badge(
                        ui,
                        format!("{}: {preset}", tr(language, "Preset", "预设")),
                        egui::Color32::LIGHT_BLUE,
                    );
                    ui.label(tr(
                        language,
                        "API and endpoint are supplied by the target preset.",
                        "API 和服务地址由目标预设提供。",
                    ));
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(tr(language, "API type", "API 类型"));
                    egui::ComboBox::from_id_salt("editor-api")
                        .selected_text(draft.api.as_str())
                        .show_ui(ui, |ui| {
                            for api in [
                                ApiKind::OpenaiResponses,
                                ApiKind::OpenaiCompletions,
                                ApiKind::AnthropicMessages,
                            ] {
                                ui.selectable_value(&mut draft.api, api, api.as_str());
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label(tr(language, "Base URL", "服务地址"));
                    ui.text_edit_singleline(&mut draft.base_url);
                });
            }
            ui.label(tr(language, "Targets", "目标"));
            ui.horizontal_wrapped(|ui| {
                for target in ["opencode", "dsh", "codex"] {
                    let mut selected = draft.targets.iter().any(|item| item == target);
                    let enabled = !is_preset || target == "dsh";
                    if ui
                        .add_enabled(enabled, egui::Checkbox::new(&mut selected, target))
                        .changed()
                    {
                        if selected {
                            draft.targets.push(target.to_string());
                        } else {
                            draft.targets.retain(|item| item != target);
                        }
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(tr(language, "Models", "模型"));
                if ui
                    .button(tr(language, "+ Add manually", "+ 手动添加"))
                    .clicked()
                {
                    draft.models.push(ModelDraft {
                        id: String::new(),
                        name: String::new(),
                    });
                }
                if ui
                    .add_enabled(
                        !self.model_fetching,
                        egui::Button::new(tr(language, "Fetch model list", "获取模型列表")),
                    )
                    .clicked()
                {
                    fetch_clicked = true;
                }
            });
            if let Some(target) = draft.targets.first() {
                ui.small(format!(
                    "{}: {target}",
                    tr(language, "Fetch from target", "获取来源目标")
                ));
            }
            if self.model_fetching {
                ui.label(tr(language, "Fetching models…", "正在获取模型…"));
            }
            if let Some(error) = &self.model_fetch_error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
            if !self.fetched_models.is_empty() {
                ui.label(tr(
                    language,
                    "Select models to add to this draft:",
                    "勾选要加入草稿的模型：",
                ));
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for model in &self.fetched_models {
                            let mut selected = self.selected_fetched_models.contains(&model.id);
                            if ui
                                .checkbox(&mut selected, format!("{} — {}", model.id, model.name))
                                .changed()
                            {
                                if selected {
                                    self.selected_fetched_models.insert(model.id.clone());
                                } else {
                                    self.selected_fetched_models.remove(&model.id);
                                }
                            }
                        }
                    });
                if ui
                    .button(tr(language, "Add selected models", "添加所选模型"))
                    .clicked()
                {
                    add_fetched_clicked = true;
                }
            }
            let mut remove_index = None;
            for (index, model) in draft.models.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(tr(language, "ID", "标识"));
                    ui.text_edit_singleline(&mut model.id);
                    ui.label(tr(language, "Name", "名称"));
                    ui.text_edit_singleline(&mut model.name);
                    if ui.button(tr(language, "Remove", "移除")).clicked() {
                        remove_index = Some(index);
                    }
                });
            }
            if let Some(index) = remove_index {
                draft.models.remove(index);
            }
            ui.horizontal(|ui| {
                apply_clicked = ui
                    .button(tr(language, "Apply draft", "应用到草稿"))
                    .clicked();
                cancel_clicked = ui.button(tr(language, "Cancel", "取消")).clicked();
            });
        }

        if fetch_clicked {
            self.start_model_fetch();
        }
        if add_fetched_clicked {
            self.add_selected_fetched_models();
        }
        if apply_clicked {
            self.accept_provider_draft();
        }
        if cancel_clicked {
            self.editor = None;
            self.editor_error = None;
            self.reset_model_fetch();
        }
        if let Some(error) = &self.editor_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
    }

    pub(crate) fn add_selected_fetched_models(&mut self) {
        let Some(draft) = self.editor.as_mut() else {
            return;
        };
        for model in &self.fetched_models {
            if self.selected_fetched_models.contains(&model.id)
                && !draft.models.iter().any(|existing| existing.id == model.id)
            {
                draft.models.push(model.clone());
            }
        }
        self.selected_fetched_models.clear();
    }
}
