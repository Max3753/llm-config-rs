use super::*;

pub(crate) struct GuiApp {
    pub(crate) manifest_path: String,
    pub(crate) manifest: Option<Manifest>,
    pub(crate) load_error: Option<String>,
    pub(crate) selected_provider: Option<String>,
    pub(crate) target: String,
    pub(crate) config_path: String,
    pub(crate) plan: Vec<ProviderChange>,
    pub(crate) plan_loaded: bool,
    pub(crate) plan_error: Option<String>,
    pub(crate) apply_confirmation: bool,
    pub(crate) apply_message: Option<String>,
    pub(crate) editor: Option<ProviderDraft>,
    pub(crate) editor_error: Option<String>,
    pub(crate) manifest_dirty: bool,
    pub(crate) output_path: String,
    pub(crate) confirm_write: bool,
    pub(crate) confirm_overwrite: bool,
    pub(crate) save_message: Option<String>,
    pub(crate) language: Language,
    pub(crate) secret_rows: Vec<crate::secrets::SecretStatus>,
    pub(crate) secret_error: Option<String>,
    pub(crate) reachability: HashMap<String, Vec<crate::probe::EndpointResult>>,
    pub(crate) reachability_pending: bool,
    pub(crate) reachability_error: Option<String>,
    pub(crate) reachability_receiver:
        Option<Receiver<Result<Vec<crate::probe::EndpointResult>, String>>>,
    pub(crate) doctor_report: crate::doctor::DoctorReport,
    pub(crate) model_fetch_generation: u64,
    pub(crate) model_fetching: bool,
    pub(crate) model_fetch_error: Option<String>,
    pub(crate) model_fetch_completed: bool,
    pub(crate) model_fetch_receiver: Option<Receiver<(u64, Result<Vec<Model>, String>)>>,
    pub(crate) fetched_models: Vec<ModelDraft>,
    pub(crate) selected_fetched_models: HashSet<String>,
    pub(crate) active_view: WorkspaceView,
    pub(crate) provider_filter: String,
    pub(crate) import_preview: Option<crate::importer::ImportPreview>,
    pub(crate) import_output_path: String,
    pub(crate) import_confirm_write: bool,
    pub(crate) import_message: Option<String>,
    pub(crate) remove_confirmation_provider: Option<String>,
    pub(crate) key_overwrite_confirmation: Option<String>,
}

#[derive(Clone)]
pub(crate) struct ProviderDraft {
    pub(crate) original_id: Option<String>,
    pub(crate) copied_from: Option<String>,
    pub(crate) id: String,
    pub(crate) preset: Option<String>,
    pub(crate) key_channel: KeyChannel,
    pub(crate) key_name: String,
    pub(crate) key_name_auto_generated: bool,
    pub(crate) key_reference_custom: Option<String>,
    pub(crate) api_key_input: String,
    pub(crate) key_by_target: HashMap<String, String>,
    pub(crate) custom_key_targets: HashSet<String>,
    pub(crate) targets: Vec<String>,
    pub(crate) api: ApiKind,
    pub(crate) base_url: String,
    pub(crate) base_url_by_target: HashMap<String, String>,
    pub(crate) models: Vec<ModelDraft>,
}

#[derive(Clone)]
pub(crate) struct ModelDraft {
    pub(crate) id: String,
    pub(crate) name: String,
}

impl GuiApp {
    pub(crate) fn new(manifest_path: String) -> Self {
        let doctor_report = crate::doctor::discover();
        let manifest_path = normalize_path_input(&manifest_path);
        let manifest_path = if manifest_path.trim().is_empty() {
            remembered_manifest_path().unwrap_or(manifest_path)
        } else {
            manifest_path
        };
        let manifest_path =
            if manifest_path.trim().is_empty() && doctor_report.manifest_paths.len() == 1 {
                doctor_report.manifest_paths[0].display().to_string()
            } else {
                manifest_path
            };
        let (manifest, mut load_error) = if manifest_path.trim().is_empty() {
            (None, None)
        } else {
            match Manifest::from_file(&manifest_path) {
                Ok(manifest) => (Some(manifest), None),
                Err(error) => (None, Some(format!("failed to read manifest: {error}"))),
            }
        };
        if let Some(manifest) = &manifest
            && let Err(errors) = manifest.validate()
        {
            load_error = Some(format!("manifest validation failed: {}", errors.join("; ")));
        }
        let has_manifest = manifest.is_some();
        if has_manifest && load_error.is_none() && !manifest_path.is_empty() {
            let _ = remember_manifest_path(&manifest_path);
        }
        let import_preview = if has_manifest {
            None
        } else {
            Some(crate::importer::build_preview(&doctor_report))
        };
        let selected_provider = manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.keys().next().cloned());
        let target = doctor_report
            .detected_targets
            .first()
            .cloned()
            .unwrap_or_default();
        let config_path = doctor_report
            .first_target_path(&target)
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let mut app = Self {
            manifest_path: manifest_path.clone(),
            manifest,
            load_error,
            selected_provider,
            target,
            config_path,
            plan: Vec::new(),
            plan_loaded: false,
            plan_error: None,
            apply_confirmation: false,
            apply_message: None,
            editor: None,
            editor_error: None,
            manifest_dirty: false,
            output_path: if has_manifest {
                manifest_path.clone()
            } else {
                String::new()
            },
            confirm_write: false,
            confirm_overwrite: false,
            save_message: None,
            language: Language::English,
            secret_rows: Vec::new(),
            secret_error: None,
            reachability: HashMap::new(),
            reachability_pending: false,
            reachability_error: None,
            reachability_receiver: None,
            doctor_report,
            model_fetch_generation: 0,
            model_fetching: false,
            model_fetch_error: None,
            model_fetch_completed: false,
            model_fetch_receiver: None,
            fetched_models: Vec::new(),
            selected_fetched_models: HashSet::new(),
            active_view: if has_manifest {
                WorkspaceView::Overview
            } else {
                WorkspaceView::Targets
            },
            provider_filter: String::new(),
            import_preview,
            import_output_path: default_manifest_path(),
            import_confirm_write: false,
            import_message: None,
            remove_confirmation_provider: None,
            key_overwrite_confirmation: None,
        };
        app.refresh_secret_status();
        app.start_reachability_check();
        app
    }

    pub(crate) fn reload_manifest(&mut self) {
        let path = if self.manifest_path.trim().is_empty()
            && self.doctor_report.manifest_paths.len() == 1
        {
            self.doctor_report.manifest_paths[0].display().to_string()
        } else {
            normalize_path_input(&self.manifest_path)
        };
        if path.is_empty() {
            self.manifest = None;
            self.load_error = None;
        } else {
            let (manifest, mut load_error) = match Manifest::from_file(&path) {
                Ok(manifest) => (Some(manifest), None),
                Err(error) => (None, Some(format!("failed to read manifest: {error}"))),
            };
            if let Some(manifest) = &manifest
                && let Err(errors) = manifest.validate()
            {
                load_error = Some(format!("manifest validation failed: {}", errors.join("; ")));
            }
            self.manifest = manifest;
            self.load_error = load_error;
        }
        self.manifest_path = path;
        if self.manifest.is_some() && self.load_error.is_none() {
            let _ = remember_manifest_path(&self.manifest_path);
            self.output_path = self.manifest_path.clone();
        } else {
            self.output_path.clear();
        }
        self.import_preview = if self.manifest.is_some() {
            None
        } else {
            Some(crate::importer::build_preview(&self.doctor_report))
        };
        self.import_message = None;
        self.import_confirm_write = false;
        self.confirm_overwrite = false;
        self.selected_provider = self
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.keys().next().cloned());
        self.editor = None;
        self.editor_error = None;
        self.remove_confirmation_provider = None;
        self.manifest_dirty = false;
        self.reset_plan();
        self.refresh_secret_status();
        self.reset_model_fetch();
        self.start_reachability_check();
        self.active_view = if self.manifest.is_some() {
            WorkspaceView::Overview
        } else {
            WorkspaceView::Targets
        };
    }

    pub(crate) fn refresh_doctor(&mut self) {
        self.doctor_report = crate::doctor::discover();
        if !self.doctor_report.target_detected(&self.target) {
            self.target = self
                .doctor_report
                .detected_targets
                .first()
                .cloned()
                .unwrap_or_default();
            self.config_path.clear();
        }
        if self.config_path.trim().is_empty() {
            self.select_first_target_config();
        }
        if self.manifest.is_none() {
            self.import_preview = Some(crate::importer::build_preview(&self.doctor_report));
        }
    }

    pub(crate) fn select_first_target_config(&mut self) {
        self.config_path = self
            .doctor_report
            .first_target_path(&self.target)
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.reset_plan();
    }

    pub(crate) fn reset_plan(&mut self) {
        self.plan.clear();
        self.plan_loaded = false;
        self.plan_error = None;
        self.apply_confirmation = false;
        self.apply_message = None;
    }

    pub(crate) fn select_target_config(&mut self, target: String, path: Option<String>) {
        self.target = target;
        if let Some(path) = path {
            self.config_path = path;
        } else {
            self.select_first_target_config();
        }
        self.reset_plan();
    }

    pub(crate) fn start_reachability_check(&mut self) {
        self.reachability.clear();
        self.reachability_error = None;
        self.reachability_pending = false;
        self.reachability_receiver = None;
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

    pub(crate) fn start_model_fetch(&mut self) {
        let Some(draft) = self.editor.as_ref() else {
            return;
        };
        if draft.preset.is_some() {
            self.model_fetch_error = Some(
                tr(
                    self.language,
                    "Preset providers do not expose a model endpoint here; enter models manually.",
                    "目标预设不提供可在此调用的模型地址，请手动填写模型。",
                )
                .to_string(),
            );
            return;
        }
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
            key_by_target: draft.key_by_target.clone(),
            preset: None,
            api: Some(draft.api),
            base_url: Some(draft.base_url.clone()),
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

    pub(crate) fn poll_background_results(&mut self) {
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
                    self.model_fetch_completed = true;
                    self.fetched_models = models
                        .into_iter()
                        .map(|model| ModelDraft {
                            id: model.id,
                            name: model.name,
                        })
                        .collect();
                }
                Ok((generation, Err(error))) if generation == self.model_fetch_generation => {
                    self.model_fetch_completed = true;
                    self.model_fetch_error = Some(error);
                }
                Err(error) => self.model_fetch_error = Some(error),
                _ => {}
            }
        }
    }

    pub(crate) fn refresh_secret_status(&mut self) {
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

    pub(crate) fn save_api_key_file(&mut self, name: String, value: String, replace: bool) {
        self.save_message = None;
        if !valid_secret_name(&name) {
            self.save_message = Some(
                tr(
                    self.language,
                    "Key file name must use letters, numbers or underscores and start with a letter or underscore",
                    "密钥文件名只能包含字母、数字和下划线，且需以字母或下划线开头",
                )
                .to_string(),
            );
            return;
        }
        if value.is_empty() {
            self.save_message =
                Some(tr(self.language, "Enter an API key first", "请先输入 API Key").to_string());
            return;
        }
        let Some(home) = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from)
        else {
            self.save_message = Some(
                tr(
                    self.language,
                    "Could not determine the user home directory",
                    "无法确定用户主目录",
                )
                .to_string(),
            );
            return;
        };
        let directory = home.join(".llmcfg").join("keys");
        let path = directory.join(&name);
        if path.exists() && !replace {
            self.key_overwrite_confirmation = Some(name.clone());
            self.save_message = Some(format!(
                "{}: {name}",
                tr(
                    self.language,
                    "Key file already exists; confirm replacement",
                    "密钥文件已存在，请确认替换",
                )
            ));
            return;
        }
        if let Err(error) = std::fs::create_dir_all(&directory) {
            self.save_message = Some(format!(
                "{}: {error}",
                tr(
                    self.language,
                    "Could not create key directory",
                    "无法创建密钥目录",
                )
            ));
            return;
        }
        #[cfg(unix)]
        if let Err(error) = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))
        } {
            self.save_message = Some(format!(
                "could not secure key directory permissions: {error}"
            ));
            return;
        }
        let write_result = if replace {
            std::fs::write(&path, value.as_bytes())
        } else {
            (|| {
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options.open(&path)?;
                std::io::Write::write_all(&mut file, value.as_bytes())
            })()
        };
        if let Err(error) = write_result {
            self.save_message = Some(format!(
                "{}: {error}",
                tr(self.language, "Could not save API key", "无法保存 API Key")
            ));
            return;
        }
        #[cfg(unix)]
        if let Err(error) = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        } {
            self.save_message = Some(format!(
                "could not secure API key file permissions: {error}"
            ));
            return;
        }
        if let Some(draft) = self.editor.as_mut() {
            draft.key_channel = KeyChannel::File;
            draft.key_name = name.clone();
            draft.key_name_auto_generated = false;
            draft.key_reference_custom = None;
            draft.api_key_input.clear();
        }
        self.key_overwrite_confirmation = None;
        self.save_message = Some(format!(
            "{}: ~/.llmcfg/keys/{name}",
            tr(
                self.language,
                "API key saved locally",
                "API Key 已保存到本地"
            )
        ));
        self.refresh_secret_status();
    }

    pub(crate) fn available_key_references(&self) -> Vec<String> {
        let mut references = std::collections::BTreeSet::new();
        if let Some(manifest) = &self.manifest {
            for provider in manifest.providers.values() {
                references.insert(provider.key.clone());
                references.extend(provider.key_by_target.values().cloned());
            }
        }
        if let Some(draft) = &self.editor {
            references.insert(format!("{}:{}", draft.key_channel.prefix(), draft.key_name));
            if let Some(reference) = &draft.key_reference_custom {
                references.insert(reference.clone());
            }
            references.extend(draft.key_by_target.values().cloned());
        }
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            let upper = name.to_ascii_uppercase();
            if ["KEY", "TOKEN", "SECRET"]
                .iter()
                .any(|part| upper.contains(part))
            {
                references.insert(format!("env:{name}"));
            }
        }
        if let Some(home) = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from)
        {
            if let Ok(entries) = std::fs::read_dir(home.join(".llmcfg").join("keys")) {
                for entry in entries.flatten() {
                    if let Some(name) = entry.file_name().to_str() {
                        references.insert(format!("file:{name}"));
                    }
                }
            }
        }
        references.retain(|reference| {
            reference
                .strip_prefix("env:")
                .is_some_and(valid_secret_name)
                || reference
                    .strip_prefix("file:")
                    .is_some_and(valid_secret_name)
        });
        references.into_iter().collect()
    }

    pub(crate) fn start_new_provider(&mut self) {
        let replaced_draft = self.editor.is_some();
        self.reset_model_fetch();
        self.selected_provider = None;
        self.active_view = WorkspaceView::Edit;
        self.editor = Some(ProviderDraft {
            original_id: None,
            copied_from: None,
            id: String::new(),
            preset: None,
            key_channel: KeyChannel::File,
            key_name: String::new(),
            key_name_auto_generated: true,
            key_reference_custom: None,
            api_key_input: String::new(),
            key_by_target: HashMap::new(),
            custom_key_targets: HashSet::new(),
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
        if replaced_draft {
            self.save_message = Some(
                tr(
                    self.language,
                    "The previous unsaved provider draft was closed.",
                    "之前未保存的服务商草稿已关闭。",
                )
                .to_string(),
            );
        }
    }

    pub(crate) fn select_provider(&mut self, provider_id: String) {
        if self.selected_provider.as_deref() == Some(provider_id.as_str()) {
            return;
        }
        let replaced_draft = self.editor.take().is_some();
        self.selected_provider = Some(provider_id);
        self.editor_error = None;
        self.reset_model_fetch();
        self.remove_confirmation_provider = None;
        if replaced_draft {
            self.save_message = Some(
                tr(
                    self.language,
                    "The previous unsaved provider draft was closed.",
                    "之前未保存的服务商草稿已关闭。",
                )
                .to_string(),
            );
        }
    }

    pub(crate) fn start_edit_provider(&mut self) {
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
            copied_from: None,
            id,
            preset: provider.preset.clone(),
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
            key_name_auto_generated: false,
            key_reference_custom: None,
            api_key_input: String::new(),
            key_by_target: provider.key_by_target.clone(),
            custom_key_targets: HashSet::new(),
            targets: provider.targets.clone(),
            api: provider.api.unwrap_or(ApiKind::OpenaiCompletions),
            base_url: provider.base_url.clone().unwrap_or_default(),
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
        self.save_message = None;
        self.remove_confirmation_provider = None;
    }

    pub(crate) fn start_duplicate_provider(&mut self) {
        let Some(source_id) = self.selected_provider.clone() else {
            return;
        };
        if self
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.get(&source_id))
            .is_none_or(|provider| provider.preset.is_some())
        {
            self.save_message = Some(
                tr(
                    self.language,
                    "Preset providers cannot be duplicated as a protocol variant",
                    "目标预设不能复制为协议变体",
                )
                .to_string(),
            );
            return;
        }
        self.start_edit_provider();
        let Some(draft) = self.editor.as_mut() else {
            return;
        };
        let source_provider = draft.id.clone();
        let duplicate_api = match draft.api {
            ApiKind::OpenaiResponses => ApiKind::OpenaiCompletions,
            ApiKind::OpenaiCompletions => ApiKind::OpenaiResponses,
            ApiKind::AnthropicMessages => ApiKind::OpenaiResponses,
        };
        let suffix = match duplicate_api {
            ApiKind::OpenaiResponses => "responses",
            ApiKind::OpenaiCompletions => "completions",
            ApiKind::AnthropicMessages => "anthropic",
        };
        let base_id = format!("{source_provider}-{suffix}");
        let mut duplicate_id = base_id.clone();
        let mut index = 2;
        while self
            .manifest
            .as_ref()
            .is_some_and(|manifest| manifest.providers.contains_key(&duplicate_id))
        {
            duplicate_id = format!("{base_id}-{index}");
            index += 1;
        }
        draft.original_id = None;
        draft.copied_from = Some(source_id.clone());
        draft.id = duplicate_id;
        draft.api = duplicate_api;
        self.active_view = WorkspaceView::Edit;
        self.save_message = Some(format!(
            "{}: {source_id}",
            tr(
                self.language,
                "Copied provider settings. Review the API type and apply as a new provider",
                "已复制服务商配置。请检查 API 类型后作为新服务商应用",
            )
        ));
    }

    pub(crate) fn accept_provider_draft(&mut self) {
        let Some(draft) = self.editor.clone() else {
            return;
        };
        if !draft.api_key_input.is_empty() {
            self.editor_error = Some(
                tr(
                    self.language,
                    "Save the API key locally or clear the field before applying this provider",
                    "请先将 API Key 保存到本地，或清空输入框，再应用服务商",
                )
                .to_string(),
            );
            return;
        }
        if draft
            .key_reference_custom
            .as_deref()
            .is_some_and(|reference| !valid_key_reference(reference))
        {
            self.editor_error = Some(
                tr(
                    self.language,
                    "Use a valid key reference such as env:API_KEY or file:API_KEY",
                    "请输入有效密钥引用，例如 env:API_KEY 或 file:API_KEY",
                )
                .to_string(),
            );
            return;
        }
        let target_set = draft.targets.iter().cloned().collect::<HashSet<_>>();
        let key_by_target = draft
            .key_by_target
            .clone()
            .into_iter()
            .filter(|(target, _)| target_set.contains(target))
            .collect::<HashMap<_, _>>();
        let base_url_by_target = if draft.preset.is_some() {
            HashMap::new()
        } else {
            draft
                .base_url_by_target
                .clone()
                .into_iter()
                .filter(|(target, _)| target_set.contains(target))
                .collect::<HashMap<_, _>>()
        };
        let mut manifest = self
            .manifest
            .as_ref()
            .map(clone_manifest)
            .unwrap_or_else(Manifest::new);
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
                key_by_target,
                preset: draft.preset.clone(),
                api: if draft.preset.is_some() {
                    None
                } else {
                    Some(draft.api)
                },
                base_url: if draft.preset.is_some() {
                    None
                } else {
                    Some(draft.base_url)
                },
                base_url_by_target,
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
        self.import_preview = None;
        self.import_message = None;
        self.selected_provider = Some(draft.id);
        self.manifest_dirty = true;
        self.reset_plan();
        self.editor = None;
        self.editor_error = None;
        self.remove_confirmation_provider = None;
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

    pub(crate) fn remove_provider_from_manifest(&mut self, provider_id: &str) {
        let Some(existing_manifest) = self.manifest.as_ref() else {
            self.save_message =
                Some(tr(self.language, "No manifest is loaded", "尚未加载配置清单").to_string());
            return;
        };
        if !existing_manifest.providers.contains_key(provider_id) {
            self.save_message = Some(format!(
                "{}: {provider_id}",
                tr(self.language, "Provider was not found", "未找到服务商",)
            ));
            return;
        }

        let mut manifest = clone_manifest(existing_manifest);
        manifest.providers.remove(provider_id);
        self.manifest = Some(manifest);
        self.selected_provider = self
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.keys().next().cloned());
        self.editor = None;
        self.editor_error = None;
        self.remove_confirmation_provider = None;
        self.manifest_dirty = true;
        self.import_preview = None;
        self.import_message = None;
        self.reset_model_fetch();
        self.reset_plan();
        self.refresh_secret_status();
        self.start_reachability_check();
        self.active_view = WorkspaceView::Overview;
        self.save_message = Some(format!(
            "{}: {provider_id}",
            tr(
                self.language,
                "Provider removed from the draft; no file has been written",
                "服务商已从草稿中移除，尚未写入文件",
            )
        ));
    }

    pub(crate) fn reset_model_fetch(&mut self) {
        self.model_fetch_generation = self.model_fetch_generation.wrapping_add(1);
        self.model_fetch_receiver = None;
        self.model_fetching = false;
        self.model_fetch_error = None;
        self.model_fetch_completed = false;
        self.fetched_models.clear();
        self.selected_fetched_models.clear();
    }

    pub(crate) fn write_manifest(&mut self) {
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
        let output_path = normalize_path_input(&self.output_path);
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
        let output = Path::new(&output_path);
        if output.exists() && !self.confirm_overwrite {
            self.save_message = Some(format!(
                "{}: {output_path}",
                tr(
                    self.language,
                    "The output file already exists; confirm overwrite before saving",
                    "输出文件已存在，请先确认覆盖再保存",
                )
            ));
            return;
        }
        if let Some(parent) = output.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            self.save_message = Some(format!(
                "{}: {error}",
                tr(
                    self.language,
                    "Failed to prepare output directory",
                    "输出目录准备失败"
                )
            ));
            return;
        }
        let write_result = if output.exists() {
            crate::opencode::replace_file_atomically(output, yaml.as_bytes())
        } else {
            crate::opencode::write_bytes_new(output, yaml.as_bytes())
        };
        match write_result {
            Ok(()) => {
                self.output_path = output_path.clone();
                self.manifest_path = output_path.clone();
                self.manifest_dirty = false;
                self.confirm_write = false;
                self.confirm_overwrite = false;
                let remembered = remember_manifest_path(&output_path);
                self.save_message = Some(format!(
                    "{}: {output_path}",
                    tr(self.language, "Manifest written", "配置已写入")
                ));
                if let Err(error) = remembered {
                    self.save_message = Some(format!(
                        "{}; {}: {error}",
                        self.save_message.as_deref().unwrap_or_default(),
                        tr(
                            self.language,
                            "path preference was not saved",
                            "路径偏好未能保存"
                        )
                    ));
                }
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

    pub(crate) fn generate_import_manifest(&mut self) {
        self.import_message = None;
        if !self.import_confirm_write {
            self.import_message = Some(
                tr(
                    self.language,
                    "Confirm generation before writing the manifest",
                    "请先勾选生成确认，再写入配置清单",
                )
                .to_string(),
            );
            return;
        }
        let output_path = normalize_path_input(&self.import_output_path);
        if output_path.is_empty() {
            self.import_message = Some(
                tr(
                    self.language,
                    "Enter an explicit manifest output path",
                    "请填写明确的配置清单输出路径",
                )
                .to_string(),
            );
            return;
        }
        let Some(preview) = self.import_preview.as_ref() else {
            self.import_message = Some(
                tr(
                    self.language,
                    "No import preview is available",
                    "没有可用的导入预览",
                )
                .to_string(),
            );
            return;
        };
        if !preview.is_ready() {
            self.import_message = Some(
                tr(
                    self.language,
                    "Resolve the blocking import issues before generating",
                    "请先处理阻断问题，再生成配置清单",
                )
                .to_string(),
            );
            return;
        }
        if Path::new(&output_path).exists() {
            self.import_message = Some(format!(
                "{}: {output_path}",
                tr(
                    self.language,
                    "Output path already exists; choose another path",
                    "输出路径已存在，请选择其他路径",
                )
            ));
            return;
        }
        let yaml = match preview.manifest.to_yaml() {
            Ok(yaml) => yaml,
            Err(error) => {
                self.import_message = Some(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "Failed to serialize imported manifest",
                        "导入配置清单序列化失败",
                    )
                ));
                return;
            }
        };
        let output = Path::new(&output_path);
        if let Some(parent) = output.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            self.import_message = Some(format!(
                "{}: {error}",
                tr(
                    self.language,
                    "Failed to prepare output directory",
                    "输出目录准备失败"
                )
            ));
            return;
        }
        if let Err(error) = crate::opencode::write_bytes_new(output, yaml.as_bytes()) {
            self.import_message = Some(format!(
                "{}: {error}",
                tr(
                    self.language,
                    "Failed to generate manifest",
                    "配置清单生成失败",
                )
            ));
            return;
        }

        let preview = self
            .import_preview
            .take()
            .expect("import preview was checked above");
        self.manifest = Some(preview.manifest);
        self.manifest_path = output_path.clone();
        self.output_path = output_path.clone();
        let remembered = remember_manifest_path(&output_path);
        self.output_path = output_path.clone();
        self.import_output_path = output_path.clone();
        self.import_confirm_write = false;
        self.manifest_dirty = false;
        self.editor = None;
        self.editor_error = None;
        self.reset_model_fetch();
        self.selected_provider = self
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.keys().next().cloned());
        self.import_message = Some(format!(
            "{}: {output_path}",
            tr(
                self.language,
                "Manifest generated and loaded",
                "配置清单已生成并加载",
            )
        ));
        if let Err(error) = remembered {
            self.import_message = Some(format!(
                "{}; {}: {error}",
                self.import_message.as_deref().unwrap_or_default(),
                tr(
                    self.language,
                    "path preference was not saved",
                    "路径偏好未能保存"
                )
            ));
        }
        self.refresh_secret_status();
        self.reset_plan();
        self.start_reachability_check();
        self.active_view = WorkspaceView::Overview;
    }

    pub(crate) fn confirm_import_target_mapping(&mut self, id: &str) {
        if let Some(preview) = self.import_preview.as_mut() {
            preview.confirm_target_mapping(id);
        }
    }

    pub(crate) fn keep_first_import_source(&mut self, id: &str) {
        if let Some(preview) = self.import_preview.as_mut() {
            preview.keep_first_source(id);
        }
    }

    pub(crate) fn skip_import_provider(&mut self, id: &str) {
        if let Some(preview) = self.import_preview.as_mut() {
            preview.skip_provider(id);
        }
    }

    pub(crate) fn refresh_plan(&mut self) {
        self.reset_plan();
        let Some(manifest) = self.manifest.as_ref() else {
            self.plan_error = Some("manifest is not available".to_string());
            return;
        };
        if let Err(errors) = manifest.validate() {
            self.plan_error = Some(format!("manifest is invalid: {}", errors.join("; ")));
            return;
        }
        self.config_path = normalize_path_input(&self.config_path);
        if self.config_path.is_empty() {
            self.plan_error = Some("enter a target config path first".to_string());
            return;
        }
        let path = Path::new(&self.config_path);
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
            Ok(plan) => {
                self.plan = plan;
                self.plan_loaded = true;
                self.apply_confirmation = false;
            }
            Err(error) => self.plan_error = Some(error),
        }
    }

    pub(crate) fn apply_target_config(&mut self) {
        self.apply_message = None;
        if !self.apply_confirmation {
            self.apply_message = Some(
                tr(
                    self.language,
                    "Confirm applying these changes before writing the target configuration",
                    "请先确认这些变更，再写入目标配置",
                )
                .to_string(),
            );
            return;
        }
        if self.manifest_dirty {
            self.apply_message = Some(
                tr(
                    self.language,
                    "Save the manifest before applying it to a target",
                    "请先保存配置清单，再应用到目标",
                )
                .to_string(),
            );
            return;
        }
        if !self.plan_loaded {
            self.apply_message = Some(
                tr(
                    self.language,
                    "Preview the target plan before applying changes",
                    "请先预览目标计划，再应用变更",
                )
                .to_string(),
            );
            return;
        }
        if self.plan.is_empty() {
            self.apply_message = Some(
                tr(
                    self.language,
                    "The target configuration already matches the manifest",
                    "目标配置已经与配置清单一致",
                )
                .to_string(),
            );
            self.apply_confirmation = false;
            return;
        }
        let Some(manifest) = self.manifest.as_ref().map(clone_manifest) else {
            self.apply_message =
                Some(tr(self.language, "Manifest is not available", "配置清单不可用").to_string());
            return;
        };
        let config_path = normalize_path_input(&self.config_path);
        if config_path.is_empty() {
            self.apply_message = Some(
                tr(
                    self.language,
                    "Enter a target configuration path first",
                    "请先填写目标配置文件路径",
                )
                .to_string(),
            );
            return;
        }
        let config_path = Path::new(&config_path);
        let backup_path = crate::opencode::managed_backup_path(config_path);
        let prepared_path = match crate::opencode::prepared_path_for_apply(config_path) {
            Ok(path) => path,
            Err(error) => {
                self.apply_message = Some(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "Could not allocate a temporary apply path",
                        "无法创建临时应用路径",
                    )
                ));
                return;
            }
        };
        let result = match self.target.as_str() {
            "opencode" => crate::opencode::apply_manifest(
                config_path,
                &backup_path,
                &prepared_path,
                &manifest,
            ),
            "dsh" => {
                crate::dsh::apply_manifest(config_path, &backup_path, &prepared_path, &manifest)
            }
            "codex" => {
                crate::codex::apply_manifest(config_path, &backup_path, &prepared_path, &manifest)
            }
            target => Err(format!(
                "GUI apply does not support custom target '{target}' yet"
            )),
        };
        let _ = std::fs::remove_file(&prepared_path);
        match result {
            Ok(()) => {
                self.apply_confirmation = false;
                self.refresh_plan();
                self.apply_message = Some(format!(
                    "{}: {}\n{}: {}",
                    tr(
                        self.language,
                        "Target configuration applied",
                        "目标配置已应用"
                    ),
                    config_path.display(),
                    tr(self.language, "Managed backup", "托管备份"),
                    backup_path.display(),
                ));
            }
            Err(error) => {
                self.apply_message = Some(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "Target configuration was not applied",
                        "目标配置未应用",
                    )
                ));
            }
        }
    }
}

pub(crate) fn valid_secret_name(name: &str) -> bool {
    let mut characters = name.chars();
    matches!(characters.next(), Some('A'..='Z' | 'a'..='z' | '_'))
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

pub(crate) fn suggested_key_name(provider_id: &str) -> String {
    let mut normalized = String::new();
    for character in provider_id.chars() {
        if character.is_ascii_alphanumeric() {
            normalized.push(character.to_ascii_uppercase());
        } else if !normalized.is_empty() && !normalized.ends_with('_') {
            normalized.push('_');
        }
    }
    while normalized.ends_with('_') {
        normalized.pop();
    }
    if normalized.is_empty() {
        normalized.push_str("PROVIDER");
    }
    if normalized
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_digit())
    {
        normalized = format!("PROVIDER_{normalized}");
    }
    format!("{normalized}_API_KEY")
}

pub(crate) fn set_default_key_reference(draft: &mut ProviderDraft, reference: &str) -> bool {
    let Some((channel, name)) = reference
        .strip_prefix("env:")
        .map(|name| (KeyChannel::Environment, name))
        .or_else(|| {
            reference
                .strip_prefix("file:")
                .map(|name| (KeyChannel::File, name))
        })
    else {
        return false;
    };
    if !valid_secret_name(name) {
        return false;
    }
    draft.key_channel = channel;
    draft.key_name = name.to_string();
    draft.key_name_auto_generated = false;
    true
}

pub(crate) fn valid_key_reference(reference: &str) -> bool {
    reference
        .strip_prefix("env:")
        .or_else(|| reference.strip_prefix("file:"))
        .is_some_and(valid_secret_name)
}
