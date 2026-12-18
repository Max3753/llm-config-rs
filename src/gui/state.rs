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
    pub(crate) editor: Option<ProviderDraft>,
    pub(crate) editor_error: Option<String>,
    pub(crate) manifest_dirty: bool,
    pub(crate) output_path: String,
    pub(crate) confirm_write: bool,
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
    pub(crate) model_fetch_receiver: Option<Receiver<(u64, Result<Vec<Model>, String>)>>,
    pub(crate) fetched_models: Vec<ModelDraft>,
    pub(crate) selected_fetched_models: HashSet<String>,
    pub(crate) active_view: WorkspaceView,
    pub(crate) provider_filter: String,
}

#[derive(Clone)]
pub(crate) struct ProviderDraft {
    pub(crate) original_id: Option<String>,
    pub(crate) id: String,
    pub(crate) preset: Option<String>,
    pub(crate) key_channel: KeyChannel,
    pub(crate) key_name: String,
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
        let selected_provider = manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.keys().next().cloned());
        let config_path = doctor_report
            .first_target_path("opencode")
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let mut app = Self {
            manifest_path,
            manifest,
            load_error,
            selected_provider,
            target: "opencode".to_string(),
            config_path,
            plan: Vec::new(),
            plan_loaded: false,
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
            doctor_report,
            model_fetch_generation: 0,
            model_fetching: false,
            model_fetch_error: None,
            model_fetch_receiver: None,
            fetched_models: Vec::new(),
            selected_fetched_models: HashSet::new(),
            active_view: if has_manifest {
                WorkspaceView::Overview
            } else {
                WorkspaceView::Targets
            },
            provider_filter: String::new(),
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
        self.selected_provider = self
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.providers.keys().next().cloned());
        self.editor = None;
        self.editor_error = None;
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
        if self.config_path.trim().is_empty() {
            self.select_first_target_config();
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

    pub(crate) fn start_new_provider(&mut self) {
        self.reset_model_fetch();
        self.editor = Some(ProviderDraft {
            original_id: None,
            id: String::new(),
            preset: None,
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
    }

    pub(crate) fn accept_provider_draft(&mut self) {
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

    pub(crate) fn reset_model_fetch(&mut self) {
        self.model_fetch_generation = self.model_fetch_generation.wrapping_add(1);
        self.model_fetch_receiver = None;
        self.model_fetching = false;
        self.model_fetch_error = None;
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
        match std::fs::write(&output_path, yaml) {
            Ok(()) => {
                self.output_path = output_path.clone();
                self.manifest_path = output_path.clone();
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
            }
            Err(error) => self.plan_error = Some(error),
        }
    }
}
