use crate::codex;
use crate::config::{ApiKind, Manifest, Model, Provider};
use crate::doctor::DoctorReport;
use crate::{dsh, opencode};
use serde_json::Value as JsonValue;
use serde_yaml::Value as YamlValue;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct ImportEntry {
    pub id: String,
    pub origin_id: String,
    pub provider: Provider,
    pub sources: Vec<String>,
    pub notes: Vec<String>,
    pub conflicts: Vec<String>,
    pub target_confirmed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportIssueKind {
    TargetMapping,
    Conflict,
    ImportError,
    ValidationError,
    Information,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportIssue {
    pub provider_id: Option<String>,
    pub kind: ImportIssueKind,
    pub message: String,
    pub blocking: bool,
}

#[derive(Debug)]
pub struct ImportPreview {
    pub manifest: Manifest,
    pub entries: Vec<ImportEntry>,
    pub sources: Vec<String>,
    pub warnings: Vec<String>,
    pub blocking_errors: Vec<String>,
    pub validation_errors: Vec<String>,
}

impl ImportPreview {
    pub fn is_ready(&self) -> bool {
        !self.issues().iter().any(|issue| issue.blocking)
    }

    pub fn issues(&self) -> Vec<ImportIssue> {
        let mut issues = Vec::new();
        for entry in &self.entries {
            if entry.provider.targets.len() > 1 && !entry.target_confirmed {
                issues.push(ImportIssue {
                    provider_id: Some(entry.id.clone()),
                    kind: ImportIssueKind::TargetMapping,
                    message: format!(
                        "{} 使用多个 target，等待确认按 target 保存配置",
                        entry.provider.targets.join(", ")
                    ),
                    blocking: true,
                });
            }
            for conflict in &entry.conflicts {
                issues.push(ImportIssue {
                    provider_id: Some(entry.id.clone()),
                    kind: ImportIssueKind::Conflict,
                    message: conflict.clone(),
                    blocking: true,
                });
            }
            for note in &entry.notes {
                issues.push(ImportIssue {
                    provider_id: Some(entry.id.clone()),
                    kind: ImportIssueKind::Information,
                    message: note.clone(),
                    blocking: false,
                });
            }
        }
        issues.extend(self.warnings.iter().map(|warning| ImportIssue {
            provider_id: None,
            kind: ImportIssueKind::Information,
            message: warning.clone(),
            blocking: false,
        }));
        issues.extend(self.blocking_errors.iter().map(|error| ImportIssue {
            provider_id: None,
            kind: ImportIssueKind::ImportError,
            message: error.clone(),
            blocking: true,
        }));
        issues.extend(self.validation_errors.iter().map(|error| ImportIssue {
            provider_id: None,
            kind: ImportIssueKind::ValidationError,
            message: error.clone(),
            blocking: true,
        }));
        issues
    }

    pub fn confirm_target_mapping(&mut self, id: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.target_confirmed = true;
        }
    }

    pub fn keep_first_source(&mut self, id: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            if !entry.conflicts.is_empty() {
                entry.notes.push("已选择保留首个来源的冲突字段".to_string());
                entry.conflicts.clear();
            }
        }
    }

    pub fn skip_provider(&mut self, id: &str) {
        self.entries.retain(|entry| entry.id != id);
        self.rebuild_manifest();
    }

    fn rebuild_manifest(&mut self) {
        self.manifest.providers = self
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.id.clone(),
                    provider_without_import_metadata(&entry.provider),
                )
            })
            .collect();
        self.validation_errors = self.manifest.validate().err().unwrap_or_default();
        if self.entries.is_empty() {
            self.validation_errors
                .push("no importable providers were found".to_string());
        }
    }
}

struct ImportCandidate {
    id: String,
    provider: Provider,
    source: String,
    notes: Vec<String>,
}

pub fn build_preview(report: &DoctorReport) -> ImportPreview {
    let mut entries = BTreeMap::<String, ImportEntry>::new();
    let mut sources = BTreeSet::new();
    let warnings = Vec::new();
    let mut blocking_errors = Vec::new();

    for path in &report.opencode_paths {
        let source = format!("OpenCode · {}", path.display());
        sources.insert(source.clone());
        match opencode::read_providers(path) {
            Ok(providers) => {
                for (id, value) in providers {
                    match opencode_candidate(&id, &value, &source) {
                        Ok(candidate) => merge_candidate(&mut entries, candidate),
                        Err(error) => blocking_errors.push(error),
                    }
                }
            }
            Err(error) => blocking_errors.push(format!("{source}: {error}")),
        }
    }

    for path in &report.dsh_paths {
        let source = format!("DSH · {}", path.display());
        sources.insert(source.clone());
        match dsh::read(path) {
            Ok(state) => {
                for (id, value) in state.current {
                    match dsh_candidate(&id, &value, &source) {
                        Ok(candidate) => merge_candidate(&mut entries, candidate),
                        Err(error) => blocking_errors.push(error),
                    }
                }
            }
            Err(error) => blocking_errors.push(format!("{source}: {error}")),
        }
    }

    for path in &report.codex_paths {
        let source = format!("Codex · {}", path.display());
        sources.insert(source.clone());
        match codex::read(path) {
            Ok(state) => {
                for (id, value) in state.current {
                    match codex_candidate(&id, &value, &source) {
                        Ok(candidate) => merge_candidate(&mut entries, candidate),
                        Err(error) => blocking_errors.push(error),
                    }
                }
            }
            Err(error) => blocking_errors.push(format!("{source}: {error}")),
        }
    }

    let entries = entries.into_values().collect::<Vec<_>>();
    let manifest = Manifest {
        version: 1,
        providers: entries
            .iter()
            .map(|entry| {
                (
                    entry.id.clone(),
                    provider_without_import_metadata(&entry.provider),
                )
            })
            .collect(),
    };

    let mut validation_errors = manifest.validate().err().unwrap_or_default();
    if entries.is_empty() {
        validation_errors.push("no importable providers were found".to_string());
    }
    ImportPreview {
        manifest,
        entries,
        sources: sources.into_iter().collect(),
        warnings,
        blocking_errors,
        validation_errors,
    }
}

fn provider_without_import_metadata(provider: &Provider) -> Provider {
    Provider {
        key: provider.key.clone(),
        targets: provider.targets.clone(),
        key_by_target: provider.key_by_target.clone(),
        preset: provider.preset.clone(),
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
    }
}

fn merge_candidate(entries: &mut BTreeMap<String, ImportEntry>, candidate: ImportCandidate) {
    let same_protocol_key = entries
        .iter()
        .find(|(_, entry)| {
            entry.origin_id == candidate.id && same_protocol(&entry.provider, &candidate.provider)
        })
        .map(|(key, _)| key.clone());

    if let Some(key) = same_protocol_key {
        merge_candidate_into(entries, &key, candidate);
        return;
    }

    if entries.values().any(|entry| entry.id == candidate.id) {
        let original_id = candidate.id.clone();
        let protocol = protocol_slug(&candidate.provider);
        let mut split_id = format!("{original_id}-{protocol}");
        let mut suffix = 2;
        while entries.values().any(|entry| entry.id == split_id) {
            split_id = format!("{original_id}-{protocol}-{suffix}");
            suffix += 1;
        }
        let mut candidate = candidate;
        candidate.notes.push(format!(
            "同名 provider 使用不同调用协议，已自动拆分为 '{split_id}'"
        ));
        candidate.id = split_id;
        let target_confirmed = candidate.provider.targets.len() <= 1;
        entries.insert(
            candidate.id.clone(),
            ImportEntry {
                id: candidate.id,
                origin_id: original_id,
                provider: candidate.provider,
                sources: vec![candidate.source],
                notes: candidate.notes,
                conflicts: Vec::new(),
                target_confirmed,
            },
        );
        return;
    }

    let target_confirmed = candidate.provider.targets.len() <= 1;
    entries.insert(
        candidate.id.clone(),
        ImportEntry {
            origin_id: candidate.id.clone(),
            id: candidate.id,
            provider: candidate.provider,
            sources: vec![candidate.source],
            notes: candidate.notes,
            conflicts: Vec::new(),
            target_confirmed,
        },
    );
}

fn merge_candidate_into(
    entries: &mut BTreeMap<String, ImportEntry>,
    entry_key: &str,
    candidate: ImportCandidate,
) {
    let ImportCandidate {
        id: _,
        provider,
        source,
        notes,
    } = candidate;
    let entry = entries
        .get_mut(entry_key)
        .expect("merge target should exist");

    if !entry.sources.iter().any(|item| item == &source) {
        entry.sources.push(source.clone());
    }
    entry.notes.extend(notes);

    for target in &provider.targets {
        let had_target = entry.provider.targets.iter().any(|item| item == target);
        let existing_key = entry.provider.key_for_target(target);
        let candidate_key = provider.key_for_target(target);
        if had_target && existing_key != candidate_key {
            entry.conflicts.push(format!(
                "key reference for target '{target}' differs: {existing_key} vs {candidate_key}"
            ));
        } else if !had_target || !entry.provider.key_by_target.contains_key(target) {
            entry
                .provider
                .key_by_target
                .insert(target.clone(), candidate_key.to_string());
        }
    }
    for (target, url) in provider.base_url_by_target {
        match entry.provider.base_url_by_target.get(&target) {
            Some(existing) if existing != &url => entry.conflicts.push(format!(
                "base URL for target '{target}' differs between sources"
            )),
            Some(_) => {}
            None => {
                entry.provider.base_url_by_target.insert(target, url);
            }
        }
    }

    for target in provider.targets {
        if !entry.provider.targets.iter().any(|item| item == &target) {
            entry.provider.targets.push(target);
            entry.target_confirmed = false;
        }
    }
    for model in provider.models {
        if let Some(existing) = entry
            .provider
            .models
            .iter_mut()
            .find(|existing| existing.id == model.id)
        {
            if existing.name != model.name && existing.name != existing.id {
                entry
                    .notes
                    .push(format!("model '{}' has different display names", model.id));
            } else if existing.name == existing.id {
                existing.name = model.name;
            }
        } else {
            entry.provider.models.push(model);
        }
    }
}

fn same_protocol(left: &Provider, right: &Provider) -> bool {
    left.preset == right.preset && left.api == right.api
}

fn protocol_slug(provider: &Provider) -> String {
    api_label(provider.api, provider.preset.as_deref())
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect()
}

fn opencode_candidate(
    id: &str,
    value: &JsonValue,
    source: &str,
) -> Result<ImportCandidate, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{source}: provider '{id}' is not an object"))?;
    let options = object.get("options").and_then(JsonValue::as_object);
    let key = options
        .and_then(|options| options.get("apiKey"))
        .and_then(opencode_key_reference)
        .ok_or_else(|| {
            format!("{source}: provider '{id}' has no supported key reference; review manually")
        })?;
    let base_url = options
        .and_then(|options| options.get("baseURL"))
        .and_then(JsonValue::as_str)
        .map(str::to_string);
    let api = object
        .get("npm")
        .and_then(JsonValue::as_str)
        .and_then(|npm| {
            if npm.contains("anthropic") {
                Some(ApiKind::AnthropicMessages)
            } else if npm.contains("openai") {
                Some(ApiKind::OpenaiCompletions)
            } else {
                None
            }
        });
    let models: Vec<Model> = object
        .get("models")
        .and_then(JsonValue::as_object)
        .map(|models| {
            models
                .iter()
                .map(|(model_id, model)| Model {
                    id: model_id.clone(),
                    name: model
                        .get("name")
                        .and_then(JsonValue::as_str)
                        .unwrap_or(model_id)
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    let mut notes = Vec::new();
    if api.is_none() {
        notes.push("API type could not be inferred".to_string());
    }
    if base_url.is_none() {
        notes.push("base URL is missing".to_string());
    }
    if models.is_empty() {
        notes.push("no models were declared".to_string());
    }
    let key_by_target = [("opencode".to_string(), key.clone())]
        .into_iter()
        .collect();
    let base_url_by_target = base_url
        .as_ref()
        .map(|url| {
            [("opencode".to_string(), url.clone())]
                .into_iter()
                .collect()
        })
        .unwrap_or_default();

    Ok(ImportCandidate {
        id: id.to_string(),
        provider: Provider {
            key,
            targets: vec!["opencode".to_string()],
            key_by_target,
            preset: None,
            api,
            base_url,
            base_url_by_target,
            models,
        },
        source: source.to_string(),
        notes,
    })
}

fn dsh_candidate(id: &str, value: &YamlValue, source: &str) -> Result<ImportCandidate, String> {
    let object = value
        .as_mapping()
        .ok_or_else(|| format!("{source}: provider '{id}' is not a mapping"))?;
    let key_name = yaml_string(object, "apiKeyEnv").ok_or_else(|| {
        format!("{source}: provider '{id}' has no apiKeyEnv reference; review manually")
    })?;
    let api = object
        .get(YamlValue::String("api".to_string()))
        .and_then(|value| serde_yaml::from_value::<ApiKind>(value.clone()).ok());
    let base_url = yaml_string(object, "baseURL");
    let preset = if api.is_none() && base_url.is_none() {
        Some("dsh".to_string())
    } else {
        None
    };
    let models: Vec<Model> = object
        .get(YamlValue::String("models".to_string()))
        .and_then(|value| serde_yaml::from_value::<Vec<Model>>(value.clone()).ok())
        .unwrap_or_default();
    let mut notes = Vec::new();
    if preset.is_some() {
        notes.push("imported as the dsh target preset".to_string());
    } else if api.is_none() {
        notes.push("API type could not be inferred".to_string());
    }
    if base_url.is_none() && preset.is_none() {
        notes.push("base URL is missing".to_string());
    }
    if models.is_empty() {
        notes.push("no models were declared".to_string());
    }
    let key = format!("env:{key_name}");
    let key_by_target = [("dsh".to_string(), key.clone())].into_iter().collect();
    let base_url_by_target = base_url
        .as_ref()
        .map(|url| [("dsh".to_string(), url.clone())].into_iter().collect())
        .unwrap_or_default();

    Ok(ImportCandidate {
        id: id.to_string(),
        provider: Provider {
            key,
            targets: vec!["dsh".to_string()],
            key_by_target,
            preset,
            api,
            base_url,
            base_url_by_target,
            models,
        },
        source: source.to_string(),
        notes,
    })
}

fn codex_candidate(id: &str, value: &JsonValue, source: &str) -> Result<ImportCandidate, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{source}: provider '{id}' is not an object"))?;
    let key_name = object
        .get("env_key")
        .and_then(JsonValue::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{source}: provider '{id}' has no env_key reference"))?;
    let base_url = object
        .get("base_url")
        .and_then(JsonValue::as_str)
        .map(str::to_string);
    let models: Vec<Model> = object
        .get("models")
        .and_then(JsonValue::as_array)
        .map(|models| {
            models
                .iter()
                .filter_map(|model| {
                    let id = model.get("id").and_then(JsonValue::as_str)?;
                    Some(Model {
                        id: id.to_string(),
                        name: id.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut notes = Vec::new();
    if codex::is_reserved_id(id) {
        notes.push("Codex reserves this provider id; review before generation".to_string());
    }
    if base_url.is_none() {
        notes.push("base URL is missing".to_string());
    }
    if models.is_empty() {
        notes.push("no models were declared".to_string());
    }
    let key = format!("env:{key_name}");
    let key_by_target = [("codex".to_string(), key.clone())].into_iter().collect();
    let base_url_by_target = base_url
        .as_ref()
        .map(|url| [("codex".to_string(), url.clone())].into_iter().collect())
        .unwrap_or_default();

    Ok(ImportCandidate {
        id: id.to_string(),
        provider: Provider {
            key,
            targets: vec!["codex".to_string()],
            key_by_target,
            preset: None,
            api: Some(ApiKind::OpenaiResponses),
            base_url,
            base_url_by_target,
            models,
        },
        source: source.to_string(),
        notes,
    })
}

fn opencode_key_reference(value: &JsonValue) -> Option<String> {
    let value = value.as_str()?.trim();
    let value = value
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
        .unwrap_or(value)
        .trim();
    if let Some(name) = value.strip_prefix("env:") {
        return non_empty_reference(name).map(|name| format!("env:{name}"));
    }
    if let Some(path) = value.strip_prefix("file:") {
        let name = path
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default();
        return non_empty_reference(name).map(|name| format!("file:{name}"));
    }
    None
}

fn non_empty_reference(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}

fn yaml_string(object: &serde_yaml::Mapping, key: &str) -> Option<String> {
    object
        .get(YamlValue::String(key.to_string()))
        .and_then(YamlValue::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
}

fn api_label(api: Option<ApiKind>, preset: Option<&str>) -> &'static str {
    if let Some(api) = api {
        api.as_str()
    } else if preset == Some("dsh") {
        "dsh"
    } else {
        "unknown"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ApiKind, Model};
    use crate::doctor::DoctorReport;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    #[test]
    fn imports_opencode_provider_without_secret_value() {
        let report = DoctorReport {
            opencode_paths: vec![fixture("opencode-matching.json")],
            ..DoctorReport::default()
        };

        let preview = build_preview(&report);
        assert!(preview.warnings.is_empty());
        assert_eq!(preview.entries.len(), 1);
        assert_eq!(preview.entries[0].provider.key, "file:TEST_API_KEY");
        assert_eq!(preview.entries[0].provider.models[0].id, "test-model");
        assert!(preview.manifest.validate().is_ok());
    }

    #[test]
    fn imports_codex_provider_with_responses_api() {
        let report = DoctorReport {
            codex_paths: vec![fixture("codex-profile.toml")],
            ..DoctorReport::default()
        };

        let preview = build_preview(&report);
        assert!(preview.warnings.is_empty());
        assert_eq!(preview.entries.len(), 1);
        assert_eq!(preview.entries[0].provider.key, "env:OPENAI_API_KEY");
        assert_eq!(
            preview.entries[0].provider.api,
            Some(ApiKind::OpenaiResponses)
        );
        assert!(!preview.is_ready());
        assert!(
            preview
                .validation_errors
                .iter()
                .any(|error| error.contains("reserved"))
        );
        assert!(
            preview.entries[0]
                .notes
                .iter()
                .any(|note| note.contains("reserves"))
        );
    }

    #[test]
    fn keeps_providers_from_multiple_tools_in_preview() {
        let report = DoctorReport {
            opencode_paths: vec![fixture("opencode-matching.json")],
            codex_paths: vec![fixture("codex-profile.toml")],
            ..DoctorReport::default()
        };

        let preview = build_preview(&report);
        assert!(
            preview
                .entries
                .iter()
                .find(|entry| entry.id == "test-provider")
                .is_some_and(|entry| entry.conflicts.is_empty())
        );
        assert!(preview.entries.iter().any(|entry| entry.id == "openai"));
    }

    #[test]
    fn blocks_generation_when_sources_have_no_importable_providers() {
        let report = DoctorReport {
            opencode_paths: vec![fixture("opencode-invalid.json")],
            ..DoctorReport::default()
        };

        let preview = build_preview(&report);
        assert!(preview.entries.is_empty());
        assert!(!preview.is_ready());
        assert!(
            preview
                .validation_errors
                .iter()
                .any(|error| error.contains("no importable providers"))
        );
    }

    #[test]
    fn merges_target_specific_keys_and_urls_without_cross_target_conflicts() {
        let mut entries = BTreeMap::new();
        let opencode_key = "file:BAILU_API_KEY".to_string();
        let dsh_key = "env:BAILU_API_KEY".to_string();
        let mut opencode_keys = BTreeMap::new();
        opencode_keys.insert("opencode".to_string(), opencode_key.clone());
        let mut dsh_keys = BTreeMap::new();
        dsh_keys.insert("dsh".to_string(), dsh_key.clone());
        let mut opencode_urls = BTreeMap::new();
        opencode_urls.insert(
            "opencode".to_string(),
            "https://opencode.example.invalid/v1".to_string(),
        );
        let mut dsh_urls = BTreeMap::new();
        dsh_urls.insert(
            "dsh".to_string(),
            "https://dsh.example.invalid/v1".to_string(),
        );

        let provider =
            |key: String,
             target: &str,
             key_by_target: BTreeMap<String, String>,
             base_url_by_target: BTreeMap<String, String>| Provider {
                key,
                targets: vec![target.to_string()],
                key_by_target: key_by_target.into_iter().collect(),
                preset: None,
                api: Some(ApiKind::OpenaiCompletions),
                base_url: Some("https://default.example.invalid/v1".to_string()),
                base_url_by_target: base_url_by_target.into_iter().collect(),
                models: vec![Model {
                    id: "shared-model".to_string(),
                    name: "Shared model".to_string(),
                }],
            };

        merge_candidate(
            &mut entries,
            ImportCandidate {
                id: "shared".to_string(),
                provider: provider(opencode_key, "opencode", opencode_keys, opencode_urls),
                source: "OpenCode".to_string(),
                notes: Vec::new(),
            },
        );
        merge_candidate(
            &mut entries,
            ImportCandidate {
                id: "shared".to_string(),
                provider: provider(dsh_key, "dsh", dsh_keys, dsh_urls),
                source: "DSH".to_string(),
                notes: Vec::new(),
            },
        );

        let entry = entries.get("shared").expect("provider should be merged");
        assert!(entry.conflicts.is_empty());
        assert_eq!(
            entry.provider.key_for_target("opencode"),
            "file:BAILU_API_KEY"
        );
        assert_eq!(entry.provider.key_for_target("dsh"), "env:BAILU_API_KEY");
        assert_eq!(
            entry.provider.base_url_for_target("opencode"),
            Some("https://opencode.example.invalid/v1")
        );
        assert_eq!(
            entry.provider.base_url_for_target("dsh"),
            Some("https://dsh.example.invalid/v1")
        );
    }

    #[test]
    fn keeps_same_target_key_conflicts_blocking() {
        let mut entries = BTreeMap::new();
        let provider = |key: &str| Provider {
            key: key.to_string(),
            targets: vec!["opencode".to_string()],
            key_by_target: [("opencode".to_string(), key.to_string())]
                .into_iter()
                .collect(),
            preset: None,
            api: Some(ApiKind::OpenaiCompletions),
            base_url: Some("https://api.example.invalid/v1".to_string()),
            base_url_by_target: [(
                "opencode".to_string(),
                "https://api.example.invalid/v1".to_string(),
            )]
            .into_iter()
            .collect(),
            models: vec![Model {
                id: "model".to_string(),
                name: "Model".to_string(),
            }],
        };

        merge_candidate(
            &mut entries,
            ImportCandidate {
                id: "same-target".to_string(),
                provider: provider("file:FIRST_KEY"),
                source: "first".to_string(),
                notes: Vec::new(),
            },
        );
        merge_candidate(
            &mut entries,
            ImportCandidate {
                id: "same-target".to_string(),
                provider: provider("env:SECOND_KEY"),
                source: "second".to_string(),
                notes: Vec::new(),
            },
        );

        let entry = entries
            .get("same-target")
            .expect("provider should be merged");
        assert_eq!(entry.conflicts.len(), 1);
        assert!(entry.conflicts[0].contains("target 'opencode'"));
    }

    #[test]
    fn automatically_splits_same_provider_id_by_protocol() {
        let mut entries = BTreeMap::new();
        let provider = |api| Provider {
            key: "file:SHARED_API_KEY".to_string(),
            targets: vec!["opencode".to_string()],
            key_by_target: [("opencode".to_string(), "file:SHARED_API_KEY".to_string())]
                .into_iter()
                .collect(),
            preset: None,
            api: Some(api),
            base_url: Some("https://gateway.example.invalid/v1".to_string()),
            base_url_by_target: [(
                "opencode".to_string(),
                "https://gateway.example.invalid/v1".to_string(),
            )]
            .into_iter()
            .collect(),
            models: vec![Model {
                id: "model".to_string(),
                name: "Model".to_string(),
            }],
        };

        merge_candidate(
            &mut entries,
            ImportCandidate {
                id: "gateway".to_string(),
                provider: provider(ApiKind::OpenaiCompletions),
                source: "OpenCode".to_string(),
                notes: Vec::new(),
            },
        );
        merge_candidate(
            &mut entries,
            ImportCandidate {
                id: "gateway".to_string(),
                provider: provider(ApiKind::AnthropicMessages),
                source: "DSH".to_string(),
                notes: Vec::new(),
            },
        );
        merge_candidate(
            &mut entries,
            ImportCandidate {
                id: "gateway".to_string(),
                provider: provider(ApiKind::AnthropicMessages),
                source: "DSH profile".to_string(),
                notes: Vec::new(),
            },
        );

        assert_eq!(entries.len(), 2);
        assert!(entries.contains_key("gateway"));
        let split = entries
            .values()
            .find(|entry| entry.id != "gateway")
            .expect("protocol variant should be split");
        assert_eq!(split.id, "gateway-anthropic-messages");
        assert!(split.notes.iter().any(|note| note.contains("自动拆分")));
        assert_eq!(split.sources.len(), 2);
    }
}
