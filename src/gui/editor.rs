use super::state::ModelDraft;
use super::state::{
    GuiApp, set_default_key_reference, suggested_key_name, valid_key_reference, valid_secret_name,
};
use super::*;

impl GuiApp {
    pub(crate) fn draw_editor(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Provider editor", "服务商编辑"));
        ui.small(tr(
            language,
            "Edit in memory, then use the write bar when the manifest is ready.",
            "修改先保存在内存中，确认配置清单准备好后再使用底部写入栏。",
        ));
        if self.editor.is_none() {
            let can_edit = self.selected_provider.is_some();
            surface_frame(ui).show(ui, |ui| {
                section_title(
                    ui,
                    tr(language, "Ready to edit", "准备编辑"),
                    tr(
                        language,
                        "Select a provider in the left panel first.",
                        "请先在左侧选择一个服务商。",
                    ),
                );
                ui.add_space(4.0);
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
            });
            return;
        }

        let mut fetch_clicked = false;
        let mut add_fetched_clicked = false;
        let mut apply_clicked = false;
        let mut cancel_clicked = false;
        let mut remove_requested_id = None;
        let mut remove_confirmed_id = None;
        let mut remove_cancelled = false;
        let mut save_key_request: Option<(String, String, bool)> = None;
        let pending_remove = self.remove_confirmation_provider.clone();
        let known_key_references = self.available_key_references();
        let detected_targets = self.doctor_report.detected_targets.clone();
        {
            let draft = self.editor.as_mut().expect("editor was checked above");
            section_title(
                ui,
                tr(language, "Provider identity", "服务商身份"),
                tr(language, "Name and target mode", "名称和目标模式"),
            );
            if let Some(source_id) = &draft.copied_from {
                status_badge(
                    ui,
                    format!("{}: {source_id}", tr(language, "Copied from", "复制来源")),
                    egui::Color32::LIGHT_BLUE,
                );
                ui.small(tr(
                    language,
                    "Base URL, key references and models were copied. Change the API type if needed, then apply as a new provider.",
                    "服务地址、密钥引用和模型已复制。按需修改 API 类型，然后作为新服务商应用。",
                ));
            }
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(tr(language, "Provider ID", "服务商标识"));
                let response = ui.text_edit_singleline(&mut draft.id);
                if response.changed()
                    && draft.original_id.is_none()
                    && draft.key_name_auto_generated
                {
                    draft.key_name = suggested_key_name(&draft.id);
                }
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
                        draft.key_by_target.retain(|target, _| target == "dsh");
                        draft.base_url_by_target.clear();
                    } else if draft.targets.is_empty() || draft.targets == ["dsh"] {
                        draft.targets = vec!["opencode".to_string()];
                    }
                }
            });
            let display_key_name = if draft.key_name.is_empty() {
                suggested_key_name(&draft.id)
            } else {
                draft.key_name.clone()
            };
            let default_reference = draft
                .key_reference_custom
                .clone()
                .unwrap_or_else(|| format!("{}:{display_key_name}", draft.key_channel.prefix()));
            let provider_id_changed = draft
                .original_id
                .as_deref()
                .is_some_and(|original_id| original_id != draft.id);
            let suggested_reference = format!(
                "{}:{}",
                draft.key_channel.prefix(),
                suggested_key_name(&draft.id)
            );
            if provider_id_changed && draft.key_name == "API_KEY" {
                ui.horizontal_wrapped(|ui| {
                    status_badge(
                        ui,
                        tr(
                            language,
                            "Generic API_KEY reference is still in use",
                            "当前仍在使用通用 API_KEY 引用",
                        ),
                        egui::Color32::YELLOW,
                    );
                    ui.small(tr(
                        language,
                        "Changing the provider ID does not replace an existing key automatically.",
                        "修改服务商 ID 不会自动替换已有密钥。",
                    ));
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(format!(
                            "{}: {suggested_reference}",
                            tr(language, "Use provider-specific reference", "使用服务商专属引用")
                        ))
                        .clicked()
                    {
                        draft.key_name = suggested_key_name(&draft.id);
                        draft.key_name_auto_generated = false;
                        draft.key_reference_custom = None;
                    }
                    ui.small(tr(
                        language,
                        "This changes the manifest reference only; the existing API_KEY file is untouched.",
                        "这只修改配置清单中的引用，不会改动已有 API_KEY 文件。",
                    ));
                });
            }
            let custom_option = "__custom_default_reference__".to_string();
            let mut selected_default_reference = Some(default_reference.clone());
            ui.horizontal(|ui| {
                ui.label(tr(language, "Default key reference", "默认密钥引用"));
                egui::ComboBox::from_id_salt("editor-default-key-reference")
                    .selected_text(&default_reference)
                    .show_ui(ui, |ui| {
                        for reference in &known_key_references {
                            ui.selectable_value(
                                &mut selected_default_reference,
                                Some(reference.clone()),
                                reference,
                            );
                        }
                        ui.selectable_value(
                            &mut selected_default_reference,
                            Some(custom_option.clone()),
                            tr(language, "Custom reference…", "自定义引用…"),
                        );
                    });
            });
            if selected_default_reference.as_deref() == Some(custom_option.as_str()) {
                draft.key_reference_custom = Some(default_reference.clone());
            } else if let Some(reference) = selected_default_reference
                && reference != default_reference
            {
                if set_default_key_reference(draft, &reference) {
                    draft.key_reference_custom = None;
                }
            }
            if let Some(reference) = draft.key_reference_custom.as_mut() {
                ui.horizontal(|ui| {
                    ui.label(tr(language, "Custom reference", "自定义引用"));
                    ui.add(
                        egui::TextEdit::singleline(reference)
                            .desired_width(320.0)
                            .hint_text("env:NAME or file:NAME"),
                    );
                });
                if valid_key_reference(reference) {
                    let reference = reference.clone();
                    set_default_key_reference(draft, &reference);
                }
            }
            ui.small(tr(
                language,
                "The default reference is used by every target unless a target override is set.",
                "默认引用用于所有目标；只有设置目标覆盖项时才会使用目标专属引用。",
            ));
            let key_prefix = match draft.key_channel {
                KeyChannel::Environment => "env",
                KeyChannel::File => "file",
            };
            ui.add_space(4.0);
            ui.label(tr(language, "API Key", "API Key"));
            ui.add(
                egui::TextEdit::singleline(&mut draft.api_key_input)
                    .password(true)
                    .desired_width(420.0)
                    .hint_text(tr(
                        language,
                        "Paste API key to save locally",
                        "粘贴 API Key 并保存到本地",
                    )),
            );
            let key_file_exists = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(std::path::PathBuf::from)
                .is_some_and(|home| {
                    home.join(".llmcfg")
                        .join("keys")
                        .join(&draft.key_name)
                        .is_file()
                });
            let confirming_replace =
                self.key_overwrite_confirmation.as_deref() == Some(draft.key_name.as_str());
            ui.horizontal_wrapped(|ui| {
                ui.small(format!(
                    "{}: ~/.llmcfg/keys/{}",
                    tr(language, "Local key file", "本地密钥文件"),
                    if draft.key_name.is_empty() {
                        &display_key_name
                    } else {
                        &draft.key_name
                    }
                ));
                let enabled = !draft.api_key_input.is_empty()
                    && valid_secret_name(&draft.key_name)
                    && draft
                        .key_reference_custom
                        .as_deref()
                        .is_none_or(valid_key_reference);
                if key_file_exists && !confirming_replace {
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(tr(
                                language,
                                "Replace saved key…",
                                "替换已保存密钥…",
                            )),
                        )
                        .clicked()
                    {
                        save_key_request =
                            Some((draft.key_name.clone(), draft.api_key_input.clone(), false));
                    }
                } else if confirming_replace {
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(tr(language, "Confirm replace", "确认替换")),
                        )
                        .clicked()
                    {
                        save_key_request =
                            Some((draft.key_name.clone(), draft.api_key_input.clone(), true));
                    }
                    if ui.button(tr(language, "Cancel", "取消")).clicked() {
                        self.key_overwrite_confirmation = None;
                    }
                } else if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(tr(
                            language,
                            "Save API key locally",
                            "保存 API Key 到本地",
                        )),
                    )
                    .clicked()
                {
                    save_key_request =
                        Some((draft.key_name.clone(), draft.api_key_input.clone(), false));
                }
            });
            ui.small(tr(
                language,
                "Saving creates or replaces the local key file and changes the default reference to file:NAME. The value is masked and cleared after saving.",
                "保存后会创建或替换本地密钥文件，并将默认引用设为 file:NAME。输入内容会被遮蔽，保存后立即清空。",
            ));
            if draft.original_id.is_none() {
                ui.small(tr(
                    language,
                    "New providers use a provider-specific key name. Existing key files are never replaced without explicit confirmation.",
                    "新建服务商会使用独立的服务商密钥名。已有密钥文件必须明确确认后才会替换。",
                ));
            }
            ui.indent("key-source-help", |ui| match draft.key_channel {
                KeyChannel::Environment => {
                    ui.label(tr(
                        language,
                        "Put the actual API key in the NAME environment variable. DSH may also read NAME from its .env file. This field stores only the variable name.",
                        "真实 API Key 要设置为名为 NAME 的环境变量；DSH 也可从自己的 .env 文件读取 NAME。此处只填变量名，不填 Key 值。",
                    ));
                }
                KeyChannel::File => {
                    ui.label(tr(
                        language,
                        "The API key is stored in ~/.llmcfg/keys/NAME when you click Save API key locally.",
                        "点击“保存 API Key 到本地”后，真实密钥会写入 ~/.llmcfg/keys/NAME。",
                    ));
                }
            });
            ui.small(tr(
                language,
                "The manifest-adjacent secrets.env file is checked for status only; it is not a runtime key source.",
                "配置清单旁的 secrets.env 仅用于状态检查，不是运行时密钥来源。",
            ));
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
            ui.add_space(5.0);
            section_title(
                ui,
                tr(language, "Target routing", "目标路由"),
                tr(
                    language,
                    "Choose targets and optional overrides",
                    "选择目标并设置可选覆盖项",
                ),
            );
            ui.label(tr(language, "Targets", "目标"));
            ui.horizontal_wrapped(|ui| {
                for target in ["opencode", "dsh", "codex"]
                    .into_iter()
                    .filter(|target| detected_targets.iter().any(|item| item == target))
                {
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
                            draft.key_by_target.remove(target);
                            draft.custom_key_targets.remove(target);
                            draft.base_url_by_target.remove(target);
                        }
                    }
                }
            });
            if detected_targets.is_empty() {
                ui.small(tr(
                    language,
                    "No detected target is available for routing.",
                    "没有检测到可用于路由的目标。",
                ));
            }
            if !draft.targets.is_empty() {
                ui.label(tr(
                    language,
                    "Target-specific key references",
                    "目标专用密钥引用",
                ));
                for target in draft.targets.clone() {
                    let current_reference = draft.key_by_target.get(&target).cloned();
                    let default_reference = format!("{}:{}", key_prefix, draft.key_name);
                    let custom_option = "__custom_reference__".to_string();
                    let mut selected_reference = current_reference.clone();
                    ui.horizontal(|ui| {
                        ui.label(&target);
                        egui::ComboBox::from_id_salt(("editor-key-target", &target))
                            .selected_text(
                                selected_reference.as_deref().unwrap_or(&default_reference),
                            )
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut selected_reference,
                                    None,
                                    format!(
                                        "{} ({default_reference})",
                                        tr(language, "Use default", "使用默认引用")
                                    ),
                                );
                                for reference in &known_key_references {
                                    ui.selectable_value(
                                        &mut selected_reference,
                                        Some(reference.clone()),
                                        reference,
                                    );
                                }
                                ui.selectable_value(
                                    &mut selected_reference,
                                    Some(custom_option.clone()),
                                    tr(language, "Enter custom reference…", "输入自定义引用…"),
                                );
                            });
                    });
                    let chose_custom =
                        selected_reference.as_deref() == Some(custom_option.as_str());
                    if chose_custom {
                        selected_reference = Some("env:".to_string());
                    }
                    if selected_reference != current_reference {
                        if let Some(reference) = selected_reference.clone() {
                            draft.key_by_target.insert(target.clone(), reference);
                        } else {
                            draft.key_by_target.remove(&target);
                        }
                    }
                    if chose_custom {
                        draft.custom_key_targets.insert(target.clone());
                    } else if selected_reference != current_reference {
                        draft.custom_key_targets.remove(&target);
                    }
                    if draft.custom_key_targets.contains(&target)
                        && let Some(reference) = draft.key_by_target.get_mut(&target)
                    {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(reference)
                                    .desired_width(320.0)
                                    .hint_text("env:NAME or file:NAME"),
                            );
                        });
                    }
                }
            }
            if !is_preset {
                ui.label(tr(
                    language,
                    "Target-specific base URLs",
                    "目标专属服务地址",
                ));
                ui.small(tr(
                    language,
                    "Optional; blank inherits the default base URL.",
                    "可选；留空则继承默认服务地址。",
                ));
                for target in draft.targets.clone() {
                    let mut base_url = draft
                        .base_url_by_target
                        .get(&target)
                        .cloned()
                        .unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label(&target);
                        let response = ui.add(egui::TextEdit::singleline(&mut base_url).hint_text(
                            tr(language, "Optional target endpoint", "可选目标服务地址"),
                        ));
                        if response.changed() {
                            if base_url.trim().is_empty() {
                                draft.base_url_by_target.remove(&target);
                            } else {
                                draft.base_url_by_target.insert(target.clone(), base_url);
                            }
                        }
                    });
                }
            }
            ui.separator();
            section_title(
                ui,
                tr(language, "Models", "模型"),
                tr(
                    language,
                    "Add manually or fetch from the first target",
                    "手动添加，或从第一个目标获取",
                ),
            );
            ui.horizontal(|ui| {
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
                        !self.model_fetching && !is_preset,
                        egui::Button::new(tr(language, "Fetch model list", "获取模型列表")),
                    )
                    .clicked()
                {
                    fetch_clicked = true;
                }
            });
            if is_preset {
                ui.small(tr(
                    language,
                    "Preset providers use target-owned configuration; enter models manually.",
                    "目标预设使用目标自带配置，请手动填写模型。",
                ));
            }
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
            if self.model_fetch_completed {
                surface_frame(ui).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(tr(language, "Available models", "可用模型"));
                        status_badge(
                            ui,
                            self.fetched_models.len().to_string(),
                            egui::Color32::LIGHT_BLUE,
                        );
                    });
                    ui.small(tr(
                        language,
                        "The list was read from the selected target endpoint. Select models to add them to this draft.",
                        "列表来自所选目标的模型端点。勾选模型后可加入当前草稿。",
                    ));
                    if self.fetched_models.is_empty() {
                        ui.label(tr(
                            language,
                            "The endpoint returned no usable models.",
                            "目标端点没有返回可用模型。",
                        ));
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(220.0)
                            .show(ui, |ui| {
                                egui::Grid::new("fetched-model-grid")
                                    .striped(true)
                                    .num_columns(3)
                                    .show(ui, |ui| {
                                        ui.strong(tr(language, "Use", "使用"));
                                        ui.strong(tr(language, "Model ID", "模型 ID"));
                                        ui.strong(tr(language, "Display name", "显示名称"));
                                        ui.end_row();
                                        for model in &self.fetched_models {
                                            let mut selected =
                                                self.selected_fetched_models.contains(&model.id);
                                            if ui.checkbox(&mut selected, "").changed() {
                                                if selected {
                                                    self.selected_fetched_models
                                                        .insert(model.id.clone());
                                                } else {
                                                    self.selected_fetched_models.remove(&model.id);
                                                }
                                            }
                                            ui.monospace(&model.id);
                                            ui.label(&model.name);
                                            ui.end_row();
                                        }
                                    });
                            });
                        ui.horizontal(|ui| {
                            ui.small(format!(
                                "{}: {}",
                                tr(language, "Selected", "已选择"),
                                self.selected_fetched_models.len()
                            ));
                            if ui
                                .button(tr(language, "Add selected models", "添加所选模型"))
                                .clicked()
                            {
                                add_fetched_clicked = true;
                            }
                        });
                    }
                });
            }
            let mut remove_index = None;
            for (index, model) in draft.models.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(tr(language, "ID", "标识"));
                    ui.text_edit_singleline(&mut model.id);
                    ui.label(tr(language, "Name", "名称"));
                    ui.text_edit_singleline(&mut model.name);
                    if ui
                        .add(
                            egui::Button::new(tr(language, "Remove", "移除"))
                                .fill(egui::Color32::from_rgb(82, 43, 48)),
                        )
                        .clicked()
                    {
                        remove_index = Some(index);
                    }
                });
            }
            if let Some(index) = remove_index {
                draft.models.remove(index);
            }
            ui.horizontal(|ui| {
                apply_clicked = ui
                    .add(
                        egui::Button::new(tr(language, "Apply draft", "应用到草稿"))
                            .fill(egui::Color32::from_rgb(30, 94, 104)),
                    )
                    .clicked();
                cancel_clicked = ui.button(tr(language, "Cancel", "取消")).clicked();
            });
            if let Some(original_id) = draft.original_id.clone() {
                ui.separator();
                if pending_remove.as_deref() == Some(original_id.as_str()) {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        tr(
                            language,
                            "Remove this provider from the in-memory manifest? The file changes only after Write.",
                            "确认从内存中的配置清单移除此服务商？文件只有在点击“写入”后才会改变。",
                        ),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .button(tr(language, "Confirm remove", "确认移除"))
                            .clicked()
                        {
                            remove_confirmed_id = Some(original_id.clone());
                        }
                        if ui
                            .button(tr(language, "Keep provider", "保留服务商"))
                            .clicked()
                        {
                            remove_cancelled = true;
                        }
                    });
                } else if ui
                    .button(tr(language, "Remove provider", "移除服务商"))
                    .clicked()
                {
                    remove_requested_id = Some(original_id);
                }
            }
        }

        if fetch_clicked {
            self.start_model_fetch();
        }
        if add_fetched_clicked {
            self.add_selected_fetched_models();
        }
        if let Some((name, value, replace)) = save_key_request {
            self.save_api_key_file(name, value, replace);
        }
        if apply_clicked {
            self.accept_provider_draft();
        }
        if let Some(id) = remove_requested_id {
            self.remove_confirmation_provider = Some(id);
        }
        if remove_cancelled {
            self.remove_confirmation_provider = None;
        }
        if let Some(id) = remove_confirmed_id {
            self.remove_provider_from_manifest(&id);
        }
        if cancel_clicked {
            self.editor = None;
            self.editor_error = None;
            self.remove_confirmation_provider = None;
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
