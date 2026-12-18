use crate::config::{ApiKind, Manifest, Model, Provider};
use crate::plan::{ChangeKind, ProviderChange, build_codex_plan, build_dsh_plan, build_plan};
use eframe::egui;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    English,
    Chinese,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyChannel {
    Environment,
    File,
}

impl KeyChannel {
    fn prefix(self) -> &'static str {
        match self {
            Self::Environment => "env",
            Self::File => "file",
        }
    }
}

pub fn run(manifest_path: String) -> Result<(), String> {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "llm-config-rs",
        options,
        Box::new(move |creation_context| {
            install_cjk_font(&creation_context.egui_ctx);
            Ok(Box::new(GuiApp::new(manifest_path)))
        }),
    )
    .map_err(|error| error.to_string())
}

fn install_cjk_font(context: &egui::Context) {
    let candidates = cjk_font_candidates();
    let Some(font_path) = candidates.into_iter().find(|path| path.is_file()) else {
        return;
    };
    let Ok(font_bytes) = std::fs::read(font_path) else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "system-cjk".to_string(),
        egui::FontData::from_owned(font_bytes).into(),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(family_fonts) = fonts.families.get_mut(&family) {
            family_fonts.push("system-cjk".to_string());
        }
    }
    context.set_fonts(fonts);
}

fn cjk_font_candidates() -> Vec<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let fonts_dir = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        return ["Deng.ttf", "simhei.ttf"]
            .into_iter()
            .map(|name| fonts_dir.join(name))
            .collect();
    }

    #[cfg(target_os = "macos")]
    {
        return [
            "/System/Library/Fonts/Supplemental/Songti.ttc",
            "/System/Library/Fonts/PingFang.ttc",
        ]
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    }

    #[cfg(target_os = "linux")]
    {
        return [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        ]
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    }

    #[allow(unreachable_code)]
    Vec::new()
}

struct GuiApp {
    manifest_path: String,
    manifest: Option<Manifest>,
    load_error: Option<String>,
    selected_provider: Option<String>,
    target: String,
    config_path: String,
    plan: Vec<ProviderChange>,
    plan_error: Option<String>,
    editor: Option<ProviderDraft>,
    editor_error: Option<String>,
    manifest_dirty: bool,
    output_path: String,
    confirm_write: bool,
    save_message: Option<String>,
    language: Language,
    secret_rows: Vec<crate::secrets::SecretStatus>,
    secret_error: Option<String>,
    reachability: HashMap<String, Vec<crate::probe::EndpointResult>>,
    reachability_pending: bool,
    reachability_error: Option<String>,
    reachability_receiver: Option<Receiver<Result<Vec<crate::probe::EndpointResult>, String>>>,
    model_fetch_generation: u64,
    model_fetching: bool,
    model_fetch_error: Option<String>,
    model_fetch_receiver: Option<Receiver<(u64, Result<Vec<Model>, String>)>>,
    fetched_models: Vec<ModelDraft>,
    selected_fetched_models: HashSet<String>,
}

#[derive(Clone)]
struct ProviderDraft {
    original_id: Option<String>,
    id: String,
    key_channel: KeyChannel,
    key_name: String,
    targets: Vec<String>,
    api: ApiKind,
    base_url: String,
    base_url_by_target: HashMap<String, String>,
    models: Vec<ModelDraft>,
}

#[derive(Clone)]
struct ModelDraft {
    id: String,
    name: String,
}

impl GuiApp {
    fn new(manifest_path: String) -> Self {
        let (manifest, mut load_error) = match Manifest::from_file(&manifest_path) {
            Ok(manifest) => (Some(manifest), None),
            Err(error) => (None, Some(format!("failed to read manifest: {error}"))),
        };
        if let Some(manifest) = &manifest
            && let Err(errors) = manifest.validate()
        {
            load_error = Some(format!("manifest validation failed: {}", errors.join("; ")));
        }
        let selected_provider = manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.keys().next().cloned());
        let mut app = Self {
            manifest_path,
            manifest,
            load_error,
            selected_provider,
            target: "opencode".to_string(),
            config_path: String::new(),
            plan: Vec::new(),
            plan_error: None,
            editor: None,
            editor_error: None,
            manifest_dirty: false,
            output_path: String::new(),
            confirm_write: false,
            save_message: None,
            language: Language::English,
            secret_rows: Vec::new(),
            secret_error: None,
            reachability: HashMap::new(),
            reachability_pending: false,
            reachability_error: None,
            reachability_receiver: None,
            model_fetch_generation: 0,
            model_fetching: false,
            model_fetch_error: None,
            model_fetch_receiver: None,
            fetched_models: Vec::new(),
            selected_fetched_models: HashSet::new(),
        };
        app.refresh_secret_status();
        app.start_reachability_check();
        app
    }

    fn start_reachability_check(&mut self) {
        self.reachability.clear();
        self.reachability_error = None;
        self.reachability_pending = false;
        let Some(manifest) = self.manifest.as_ref() else {
            return;
        };
        if let Err(errors) = manifest.validate() {
            self.reachability_error = Some(errors.join("; "));
            return;
        }
        let manifest_yaml = match manifest.to_yaml() {
            Ok(yaml) => yaml,
            Err(error) => {
                self.reachability_error = Some(error.to_string());
                return;
            }
        };
        let (sender, receiver) = mpsc::channel();
        self.reachability_receiver = Some(receiver);
        self.reachability_pending = true;
        std::thread::spawn(move || {
            let result = (|| {
                let manifest = Manifest::from_yaml(&manifest_yaml)
                    .map_err(|error| format!("failed to read manifest: {error}"))?;
                manifest.validate().map_err(|errors| errors.join("; "))?;
                let home = std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(std::path::PathBuf::from);
                let keys_dir = home.as_ref().map(|path| path.join(".llmcfg").join("keys"));
                let dsh_root = std::env::var_os("DSH_HOME").map(std::path::PathBuf::from);
                let environment = std::env::vars().collect::<BTreeMap<_, _>>();
                let sources = crate::probe::KeySources {
                    keys_dir: keys_dir.as_deref(),
                    dsh_root: dsh_root.as_deref(),
                    environment: &environment,
                };
                Ok(crate::probe::probe_manifest(
                    &manifest,
                    None,
                    &crate::probe::TcpProbeClient::default(),
                    std::time::Duration::from_secs(8),
                    sources,
                ))
            })();
            let _ = sender.send(result);
        });
    }

    fn start_model_fetch(&mut self) {
        let Some(draft) = self.editor.as_ref() else {
            return;
        };
        if draft.id.trim().is_empty() || draft.key_name.trim().is_empty() {
            self.model_fetch_error = Some(
                tr(
                    self.language,
                    "Enter the provider ID and key reference first.",
                    "请先填写服务商标识和密钥引用。",
                )
                .to_string(),
            );
            return;
        }
        if draft.targets.is_empty() {
            self.model_fetch_error = Some(
                tr(
                    self.language,
                    "Select a target before fetching models.",
                    "请先选择目标，再获取模型。",
                )
                .to_string(),
            );
            return;
        }
        let target = draft.targets[0].clone();
        let provider = Provider {
            key: format!("{}:{}", draft.key_channel.prefix(), draft.key_name),
            targets: draft.targets.clone(),
            api: draft.api,
            base_url: draft.base_url.clone(),
            base_url_by_target: draft.base_url_by_target.clone(),
            models: draft
                .models
                .iter()
                .map(|model| Model {
                    id: model.id.clone(),
                    name: model.name.clone(),
                })
                .collect(),
        };
        self.model_fetch_generation = self.model_fetch_generation.wrapping_add(1);
        let generation = self.model_fetch_generation;
        let (sender, receiver) = mpsc::channel();
        self.model_fetch_receiver = Some(receiver);
        self.model_fetching = true;
        self.model_fetch_error = None;
        self.fetched_models.clear();
        self.selected_fetched_models.clear();
        std::thread::spawn(move || {
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(std::path::PathBuf::from);
            let keys_dir = home.as_ref().map(|path| path.join(".llmcfg").join("keys"));
            let dsh_root = std::env::var_os("DSH_HOME").map(std::path::PathBuf::from);
            let environment = std::env::vars().collect::<BTreeMap<_, _>>();
            let sources = crate::probe::KeySources {
                keys_dir: keys_dir.as_deref(),
                dsh_root: dsh_root.as_deref(),
                environment: &environment,
            };
            let result = crate::probe::fetch_provider_models(
                &provider,
                Some(&target),
                &crate::probe::TcpProbeClient::default(),
                std::time::Duration::from_secs(10),
                sources,
            );
            let _ = sender.send((generation, result));
        });
    }

    fn poll_background_results(&mut self) {
        let reachability_result =
            self.reachability_receiver
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(result) => Some(result),
                    Err(TryRecvError::Disconnected) => {
                        Some(Err("reachability check stopped".to_string()))
                    }
                    Err(TryRecvError::Empty) => None,
                });
        if let Some(result) = reachability_result {
            self.reachability_receiver = None;
            self.reachability_pending = false;
            match result {
                Ok(results) => {
                    for result in results {
                        self.reachability
                            .entry(result.provider_id.clone())
                            .or_default()
                            .push(result);
                    }
                }
                Err(error) => self.reachability_error = Some(error),
            }
        }

        let model_result =
            self.model_fetch_receiver
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(result) => Some(Ok(result)),
                    Err(TryRecvError::Disconnected) => {
                        Some(Err("model list request stopped".to_string()))
                    }
                    Err(TryRecvError::Empty) => None,
                });
        if let Some(result) = model_result {
            self.model_fetch_receiver = None;
            self.model_fetching = false;
            match result {
                Ok((generation, Ok(models))) if generation == self.model_fetch_generation => {
                    self.fetched_models = models
                        .into_iter()
                        .map(|model| ModelDraft {
                            id: model.id,
                            name: model.name,
                        })
                        .collect();
                }
                Ok((generation, Err(error))) if generation == self.model_fetch_generation => {
                    self.model_fetch_error = Some(error);
                }
                Err(error) => self.model_fetch_error = Some(error),
                _ => {}
            }
        }
    }

    fn refresh_secret_status(&mut self) {
        self.secret_rows.clear();
        self.secret_error = None;
        let Some(manifest) = self.manifest.as_ref() else {
            return;
        };
        let manifest_parent = Path::new(&self.manifest_path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let secrets_file = manifest_parent.join("secrets.env");
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from);
        let keys_dir = home.as_ref().map(|path| path.join(".llmcfg").join("keys"));
        let dsh_root = std::env::var_os("DSH_HOME").map(std::path::PathBuf::from);
        let environment_names = crate::secrets::process_environment_names_for_cli();
        match crate::secrets::check_manifest(
            manifest,
            crate::secrets::CheckOptions {
                secrets_file: &secrets_file,
                keys_dir: keys_dir.as_deref(),
                dsh_root: dsh_root.as_deref(),
                environment_names: &environment_names,
            },
        ) {
            Ok(report) => self.secret_rows = report.rows,
            Err(error) => self.secret_error = Some(error),
        }
    }

    fn start_new_provider(&mut self) {
        self.reset_model_fetch();
        self.editor = Some(ProviderDraft {
            original_id: None,
            id: String::new(),
            key_channel: KeyChannel::Environment,
            key_name: "API_KEY".to_string(),
            targets: vec!["opencode".to_string()],
            api: ApiKind::OpenaiResponses,
            base_url: String::new(),
            base_url_by_target: HashMap::new(),
            models: vec![ModelDraft {
                id: String::new(),
                name: String::new(),
            }],
        });
        self.editor_error = None;
    }

    fn start_edit_provider(&mut self) {
        let Some(id) = self.selected_provider.clone() else {
            return;
        };
        let Some(provider) = self
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.get(&id))
        else {
            return;
        };
        let draft = ProviderDraft {
            original_id: Some(id.clone()),
            id,
            key_channel: if provider.key.starts_with("file:") {
                KeyChannel::File
            } else {
                KeyChannel::Environment
            },
            key_name: provider
                .key
                .strip_prefix("env:")
                .or_else(|| provider.key.strip_prefix("file:"))
                .unwrap_or(&provider.key)
                .to_string(),
            targets: provider.targets.clone(),
            api: provider.api,
            base_url: provider.base_url.clone(),
            base_url_by_target: provider.base_url_by_target.clone(),
            models: provider
                .models
                .iter()
                .map(|model| ModelDraft {
                    id: model.id.clone(),
                    name: model.name.clone(),
                })
                .collect(),
        };
        self.reset_model_fetch();
        self.editor = Some(draft);
        self.editor_error = None;
    }

    fn accept_provider_draft(&mut self) {
        let Some(draft) = self.editor.clone() else {
            return;
        };
        let Some(mut manifest) = self.manifest.as_ref().map(clone_manifest) else {
            self.editor_error = Some("manifest is not available".to_string());
            return;
        };
        if draft.original_id.as_deref() != Some(draft.id.as_str())
            && manifest.providers.contains_key(&draft.id)
        {
            self.editor_error = Some(format!("provider '{}' already exists", draft.id));
            return;
        }
        if let Some(old_id) = &draft.original_id {
            manifest.providers.remove(old_id);
        }
        manifest.add_provider(
            draft.id.clone(),
            Provider {
                key: format!("{}:{}", draft.key_channel.prefix(), draft.key_name),
                targets: draft.targets,
                api: draft.api,
                base_url: draft.base_url,
                base_url_by_target: draft.base_url_by_target,
                models: draft
                    .models
                    .into_iter()
                    .map(|model| Model {
                        id: model.id,
                        name: model.name,
                    })
                    .collect(),
            },
        );
        if let Err(errors) = manifest.validate() {
            self.editor_error = Some(errors.join("; "));
            return;
        }
        self.manifest = Some(manifest);
        self.selected_provider = Some(draft.id);
        self.manifest_dirty = true;
        self.editor = None;
        self.editor_error = None;
        self.save_message = Some(
            tr(
                self.language,
                "Draft updated in memory; no file has been written",
                "草稿已更新，尚未写入文件",
            )
            .to_string(),
        );
        self.refresh_secret_status();
        self.reset_model_fetch();
        self.start_reachability_check();
    }

    fn reset_model_fetch(&mut self) {
        self.model_fetch_generation = self.model_fetch_generation.wrapping_add(1);
        self.model_fetch_receiver = None;
        self.model_fetching = false;
        self.model_fetch_error = None;
        self.fetched_models.clear();
        self.selected_fetched_models.clear();
    }

    fn write_manifest(&mut self) {
        self.save_message = None;
        if !self.confirm_write {
            self.save_message = Some(
                tr(
                    self.language,
                    "Confirm the write before saving",
                    "请先勾选写入确认",
                )
                .to_string(),
            );
            return;
        }
        let output_path = self.output_path.trim();
        if output_path.is_empty() {
            self.save_message = Some(
                tr(
                    self.language,
                    "Enter an explicit output path",
                    "请填写明确的输出路径",
                )
                .to_string(),
            );
            return;
        }
        let Some(manifest) = self.manifest.as_ref() else {
            self.save_message =
                Some(tr(self.language, "Manifest is not available", "配置清单不可用").to_string());
            return;
        };
        if let Err(errors) = manifest.validate() {
            self.save_message = Some(format!(
                "{}: {}",
                tr(self.language, "Manifest is invalid", "配置清单无效"),
                errors.join("; ")
            ));
            return;
        }
        let yaml = match manifest.to_yaml() {
            Ok(yaml) => yaml,
            Err(error) => {
                self.save_message = Some(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "Failed to serialize manifest",
                        "配置清单序列化失败"
                    )
                ));
                return;
            }
        };
        match std::fs::write(output_path, yaml) {
            Ok(()) => {
                self.manifest_path = output_path.to_string();
                self.manifest_dirty = false;
                self.confirm_write = false;
                self.save_message = Some(format!(
                    "{}: {output_path}",
                    tr(self.language, "Manifest written", "配置已写入")
                ));
                self.refresh_secret_status();
                self.start_reachability_check();
            }
            Err(error) => {
                self.save_message = Some(format!(
                    "{}: {error}",
                    tr(self.language, "Failed to write manifest", "配置写入失败")
                ));
            }
        }
    }

    fn refresh_plan(&mut self) {
        self.plan.clear();
        self.plan_error = None;
        let Some(manifest) = self.manifest.as_ref() else {
            self.plan_error = Some("manifest is not available".to_string());
            return;
        };
        if let Err(errors) = manifest.validate() {
            self.plan_error = Some(format!("manifest is invalid: {}", errors.join("; ")));
            return;
        }
        if self.config_path.trim().is_empty() {
            self.plan_error = Some("enter a target config path first".to_string());
            return;
        }
        let path = Path::new(self.config_path.trim());
        let result = match self.target.as_str() {
            "opencode" => crate::opencode::read_providers(path)
                .and_then(|current| build_plan(manifest, &current)),
            "dsh" => crate::dsh::read(path).and_then(|state| build_dsh_plan(manifest, &state)),
            "codex" => {
                crate::codex::read(path).and_then(|state| build_codex_plan(manifest, &state))
            }
            target => Err(format!(
                "GUI plan does not support custom target '{target}' yet"
            )),
        };
        match result {
            Ok(plan) => self.plan = plan,
            Err(error) => self.plan_error = Some(error),
        }
    }

    fn draw_provider_list(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Providers", "服务商"));
        if ui
            .button(tr(language, "Refresh reachability", "刷新可达状态"))
            .clicked()
        {
            self.start_reachability_check();
        }
        if let Some(error) = &self.reachability_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if ui
            .button(tr(language, "+ New provider", "+ 新增服务商"))
            .clicked()
        {
            self.start_new_provider();
        }
        let Some(manifest) = self.manifest.as_ref() else {
            ui.label(tr(language, "No manifest loaded", "尚未加载配置"));
            return;
        };
        let provider_ids = manifest.providers.keys().cloned().collect::<Vec<_>>();
        for provider_id in provider_ids {
            let selected = self.selected_provider.as_deref() == Some(provider_id.as_str());
            ui.horizontal(|ui| {
                if ui.selectable_label(selected, &provider_id).clicked() {
                    self.selected_provider = Some(provider_id.clone());
                }
                let (label, color) = self.reachability_label(&provider_id);
                ui.colored_label(color, label);
            });
        }
    }

    fn reachability_label(&self, provider_id: &str) -> (&'static str, egui::Color32) {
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

    fn draw_provider_details(&self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Provider details", "服务商详情"));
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
        ui.label(format!("{}: {provider_id}", tr(language, "ID", "标识")));
        ui.label(format!("API: {}", provider.api.as_str()));
        ui.label(format!(
            "{}: {}",
            tr(language, "Base URL", "服务地址"),
            provider.base_url
        ));
        ui.label(format!(
            "{}: {}",
            tr(language, "Key reference", "密钥引用"),
            provider.key
        ));
        ui.label(format!(
            "{}: {}",
            tr(language, "Targets", "目标"),
            provider.targets.join(", ")
        ));
        ui.separator();
        ui.label(tr(language, "Models", "模型"));
        for model in &provider.models {
            ui.label(format!("• {} — {}", model.id, model.name));
        }
    }

    fn draw_editor(&mut self, ui: &mut egui::Ui) {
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
            ui.label(tr(language, "Targets", "目标"));
            for target in ["opencode", "dsh", "codex"] {
                let mut selected = draft.targets.iter().any(|item| item == target);
                if ui.checkbox(&mut selected, target).changed() {
                    if selected {
                        draft.targets.push(target.to_string());
                    } else {
                        draft.targets.retain(|item| item != target);
                    }
                }
            }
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

    fn add_selected_fetched_models(&mut self) {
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

    fn draw_manifest_write(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Save manifest", "保存配置清单"));
        ui.label(if self.manifest_dirty {
            tr(
                language,
                "There are unsaved in-memory changes",
                "有尚未写入文件的草稿修改",
            )
        } else {
            tr(
                language,
                "No unsaved in-memory changes",
                "没有未写入的草稿修改",
            )
        });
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

    fn draw_plan(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.heading(tr(language, "Read-only plan preview", "只读计划预览"));
        ui.horizontal(|ui| {
            ui.label(tr(language, "Target", "目标"));
            egui::ComboBox::from_id_salt("gui-target")
                .selected_text(&self.target)
                .show_ui(ui, |ui| {
                    for target in ["opencode", "dsh", "codex"] {
                        ui.selectable_value(&mut self.target, target.to_string(), target);
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label(tr(language, "Config path", "配置文件路径"));
            ui.text_edit_singleline(&mut self.config_path);
        });
        if ui
            .button(tr(language, "Preview plan", "预览计划"))
            .clicked()
        {
            self.refresh_plan();
        }
        if let Some(error) = &self.plan_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        for change in &self.plan {
            ui.label(format!(
                "{}: {}",
                change.id,
                change_kind_label(&change.kind)
            ));
        }
        if self.plan.is_empty() && self.plan_error.is_none() {
            ui.label(tr(language, "No plan loaded", "尚无计划结果"));
        }
    }

    fn draw_secret_status(&mut self, ui: &mut egui::Ui) {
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
                    ui.label(status_text(language, row.opencode_ready));
                    ui.label(status_text(language, row.dsh_ready));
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

impl eframe::App for GuiApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_results();
        if self.reachability_pending || self.model_fetching {
            context.request_repaint_after(std::time::Duration::from_millis(100));
        }
        egui::TopBottomPanel::top("header").show(context, |ui| {
            ui.horizontal(|ui| {
                ui.heading("llm-config-rs");
                ui.separator();
                ui.label(format!(
                    "{}: {}",
                    tr(self.language, "Manifest", "配置清单"),
                    self.manifest_path
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .selectable_label(self.language == Language::Chinese, "中文")
                        .clicked()
                    {
                        self.language = Language::Chinese;
                    }
                    if ui
                        .selectable_label(self.language == Language::English, "English")
                        .clicked()
                    {
                        self.language = Language::English;
                    }
                });
            });
            if let Some(error) = &self.load_error {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!(
                        "{}: {error}",
                        tr(self.language, "Manifest issue", "配置问题")
                    ),
                );
            } else {
                ui.colored_label(
                    egui::Color32::LIGHT_GREEN,
                    tr(self.language, "Manifest loaded", "配置已加载"),
                );
            }
        });
        egui::SidePanel::left("providers")
            .resizable(true)
            .default_width(210.0)
            .show(context, |ui| self.draw_provider_list(ui));
        egui::CentralPanel::default().show(context, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                ui.group(|ui| self.draw_provider_details(ui));
                ui.add_space(8.0);
                ui.group(|ui| self.draw_editor(ui));
                ui.add_space(8.0);
                ui.group(|ui| self.draw_secret_status(ui));
                ui.add_space(8.0);
                ui.group(|ui| self.draw_plan(ui));
                ui.add_space(8.0);
                ui.group(|ui| self.draw_manifest_write(ui));
                ui.add_space(10.0);
            });
        });
    }
}

fn tr(language: Language, english: &'static str, chinese: &'static str) -> &'static str {
    match language {
        Language::English => english,
        Language::Chinese => chinese,
    }
}

fn status_text(language: Language, status: Option<bool>) -> &'static str {
    match status {
        Some(true) => tr(language, "Available", "可用"),
        Some(false) => tr(language, "Missing", "缺失"),
        None => tr(language, "Not used", "未使用"),
    }
}

fn clone_manifest(manifest: &Manifest) -> Manifest {
    Manifest {
        version: manifest.version,
        providers: manifest
            .providers
            .iter()
            .map(|(id, provider)| {
                (
                    id.clone(),
                    Provider {
                        key: provider.key.clone(),
                        targets: provider.targets.clone(),
                        api: provider.api,
                        base_url: provider.base_url.clone(),
                        base_url_by_target: provider.base_url_by_target.clone(),
                        models: provider
                            .models
                            .iter()
                            .map(|model| Model {
                                id: model.id.clone(),
                                name: model.name.clone(),
                            })
                            .collect(),
                    },
                )
            })
            .collect(),
    }
}

fn change_kind_label(kind: &ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Add => "add",
        ChangeKind::Update => "update",
        ChangeKind::Unchanged => "unchanged",
    }
}
