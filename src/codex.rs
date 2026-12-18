use crate::config::{ApiKind, Manifest, Provider};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

pub const TARGET: &str = "codex";
pub const RESERVED_IDS: [&str; 3] = ["openai", "ollama", "lmstudio"];
pub const WIRE_API: &str = "responses";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub lines: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub lines: Range<usize>,
    pub model: Option<String>,
    pub model_provider: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CodexState {
    pub raw: String,
    pub eol: String,
    pub lines: Vec<String>,
    pub tables: Vec<Table>,
    pub profiles: Vec<Profile>,
    pub current: BTreeMap<String, Value>,
    pub unknown_lines: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderResult {
    pub raw: String,
    pub replaced: Vec<String>,
    pub added: Vec<String>,
}

pub fn is_reserved_id(id: &str) -> bool {
    RESERVED_IDS.contains(&id)
}

pub fn read(path: &Path) -> Result<CodexState, String> {
    let raw = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse(&raw)
}

pub fn parse(raw: &str) -> Result<CodexState, String> {
    let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" }.to_string();
    let lines: Vec<String> = raw
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect();
    let tables = locate_tables(&lines);
    let mut current = BTreeMap::new();
    let mut unknown_lines = BTreeMap::new();

    for table in &tables {
        if let Some(id) = provider_id(&table.name) {
            let (values, unknown) = parse_table(&lines, table)?;
            let models = profiles_for_provider(&lines, &tables, &id)?;
            let mut provider = values;
            provider.insert("models".to_string(), Value::Array(models));
            current.insert(id.clone(), Value::Object(provider));
            if !unknown.is_empty() {
                unknown_lines.insert(id, unknown);
            }
        }
    }

    let profiles = tables
        .iter()
        .filter_map(|table| {
            let name = profile_name_of(&table.name)?;
            let (values, _) = parse_table(&lines, table).ok()?;
            Some(Profile {
                name,
                lines: table.lines.clone(),
                model: values.get("model").and_then(value_as_string),
                model_provider: values.get("model_provider").and_then(value_as_string),
            })
        })
        .collect();

    Ok(CodexState {
        raw: raw.to_string(),
        eol,
        lines,
        tables,
        profiles,
        current,
        unknown_lines,
    })
}

pub fn desired_provider(
    id: &str,
    provider: &Provider,
    existing: Option<&Value>,
) -> Result<Value, String> {
    if is_reserved_id(id) {
        return Err(format!(
            "codex: provider id '{id}' is reserved by a built-in provider ({})",
            RESERVED_IDS.join(", ")
        ));
    }
    let api = provider
        .api
        .ok_or_else(|| "codex provider is missing api".to_string())?;
    if !matches!(api, ApiKind::OpenaiResponses) {
        return Err(format!(
            "codex does not support {}; use openai-responses",
            api.as_str()
        ));
    }

    let key = provider
        .key
        .strip_prefix("env:")
        .or_else(|| provider.key.strip_prefix("file:"))
        .ok_or_else(|| "key must use env:NAME or file:NAME".to_string())?;
    if key.trim().is_empty() {
        return Err("key reference name must not be empty".to_string());
    }

    let mut desired = Map::new();
    let existing_map = existing.and_then(Value::as_object);
    desired.insert(
        "name".to_string(),
        existing_map
            .and_then(|map| map.get("name"))
            .cloned()
            .unwrap_or_else(|| Value::String(id.to_string())),
    );
    let base_url = provider
        .base_url
        .as_ref()
        .ok_or_else(|| "codex provider is missing baseURL".to_string())?;
    desired.insert(
        "base_url".to_string(),
        Value::String(
            provider
                .base_url_by_target
                .get(TARGET)
                .unwrap_or(base_url)
                .clone(),
        ),
    );
    desired.insert("env_key".to_string(), Value::String(key.to_string()));
    desired.insert("wire_api".to_string(), Value::String(WIRE_API.to_string()));

    if let Some(existing_map) = existing_map {
        for (key, value) in existing_map {
            if !matches!(
                key.as_str(),
                "name" | "base_url" | "env_key" | "wire_api" | "models"
            ) {
                desired.insert(key.clone(), value.clone());
            }
        }
    }

    desired.insert(
        "models".to_string(),
        Value::Array(
            provider
                .models
                .iter()
                .map(|model| json!({ "id": model.id }))
                .collect(),
        ),
    );
    Ok(Value::Object(desired))
}

pub fn desired_providers(
    manifest: &Manifest,
    state: &CodexState,
) -> Result<BTreeMap<String, Value>, String> {
    manifest
        .providers
        .iter()
        .filter(|(_, provider)| provider.targets.iter().any(|target| target == TARGET))
        .map(|(id, provider)| {
            desired_provider(id, provider, state.current.get(id)).map(|value| (id.clone(), value))
        })
        .collect()
}

pub fn profile_name(id: &str, model_id: &str, model_count: usize) -> String {
    if model_count == 1 {
        id.to_string()
    } else {
        format!("{}-{}", id, slug(model_id))
    }
}

pub fn render(
    state: &CodexState,
    managed: &BTreeMap<String, Value>,
) -> Result<RenderResult, String> {
    let mut replacements: Vec<(String, Range<usize>, Vec<String>)> = Vec::new();
    let mut additions: Vec<(String, Vec<String>)> = Vec::new();
    let table_by_name: BTreeMap<&str, &Table> = state
        .tables
        .iter()
        .map(|table| (table.name.as_str(), table))
        .collect();
    let mut wanted_profiles = Vec::new();

    for (id, provider) in managed {
        let object = provider
            .as_object()
            .ok_or_else(|| format!("codex provider '{id}' must be an object"))?;
        let provider_lines = render_provider(id, object, state.unknown_lines.get(id));
        let table_name = format!("model_providers.{}", toml_key(id));
        if let Some(table) = table_by_name.get(table_name.as_str()) {
            replacements.push((table.name.clone(), table.lines.clone(), provider_lines));
        } else {
            additions.push((table_name, provider_lines));
        }

        let models = object
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("codex provider '{id}' has no models"))?;
        for model in models {
            let model_id = model
                .get("id")
                .and_then(value_as_string)
                .ok_or_else(|| format!("codex provider '{id}' has an invalid model"))?;
            let name = profile_name(id, &model_id, models.len());
            wanted_profiles.push(name.clone());
            let body = vec![
                format!("[profiles.{}]", toml_key(&name)),
                format!("model = {}", toml_value(&Value::String(model_id))),
                format!(
                    "model_provider = {}",
                    toml_value(&Value::String(id.clone()))
                ),
            ];
            let table_name = format!("profiles.{}", toml_key(&name));
            if let Some(table) = table_by_name.get(table_name.as_str()) {
                replacements.push((table.name.clone(), table.lines.clone(), body));
            } else {
                additions.push((table_name, body));
            }
        }
    }

    for profile in &state.profiles {
        let Some(provider_id) = profile.model_provider.as_deref() else {
            continue;
        };
        let Some(provider) = managed.get(provider_id).and_then(Value::as_object) else {
            continue;
        };
        let owns_profile = provider
            .get("models")
            .and_then(Value::as_array)
            .is_some_and(|models| {
                models.iter().any(|model| {
                    model
                        .get("id")
                        .and_then(value_as_string)
                        .is_some_and(|model_id| {
                            profile.name == profile_name(provider_id, &model_id, models.len())
                        })
                })
            });
        if !owns_profile && !wanted_profiles.iter().any(|name| name == &profile.name) {
            replacements.push((profile.name.clone(), profile.lines.clone(), Vec::new()));
        }
    }

    let mut lines = state.lines.clone();
    replacements.sort_by(|left, right| right.1.start.cmp(&left.1.start));
    for (_, range, replacement) in &replacements {
        let mut rendered = replacement.clone();
        if !rendered.is_empty() {
            rendered.push(String::new());
        }
        lines.splice(range.clone(), rendered);
    }

    let added = additions.iter().map(|(name, _)| name.clone()).collect();
    if !additions.is_empty() {
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.push(String::new());
        for (_, block) in &additions {
            lines.extend(block.iter().cloned());
            lines.push(String::new());
        }
    }

    Ok(RenderResult {
        raw: lines.join(&state.eol),
        replaced: replacements.into_iter().map(|(name, _, _)| name).collect(),
        added,
    })
}

pub fn verify(path: &Path, manifest: &Manifest) -> Result<(), String> {
    let state = read(path)?;
    let desired = desired_providers(manifest, &state)?;
    for (id, expected) in desired {
        let actual = state
            .current
            .get(&id)
            .ok_or_else(|| format!("applied Codex config missing provider '{id}'"))?;
        if normalize_provider(actual) != normalize_provider(&expected) {
            return Err(format!(
                "applied Codex config provider '{id}' does not match desired configuration"
            ));
        }
    }
    Ok(())
}

pub fn apply_manifest(
    source_path: &Path,
    backup_path: &Path,
    prepared_path: &Path,
    manifest: &Manifest,
) -> Result<(), String> {
    validate_manifest(manifest)?;
    let state = read(source_path)?;
    let managed = desired_providers(manifest, &state)?;
    if managed
        .iter()
        .all(|(id, desired)| state.current.get(id) == Some(desired))
    {
        return Ok(());
    }

    crate::opencode::ensure_target_writable(source_path)?;
    crate::opencode::ensure_distinct_apply_paths(source_path, backup_path, prepared_path)?;
    let original = std::fs::read(source_path).map_err(|error| error.to_string())?;
    crate::opencode::backup_config(source_path, backup_path)?;
    let rendered = render(&state, &managed)?;
    crate::opencode::write_bytes_new(prepared_path, rendered.raw.as_bytes())?;
    crate::opencode::ensure_source_unchanged(source_path, &original)?;
    crate::opencode::commit_prepared_file_with_rollback(prepared_path, backup_path, source_path)?;
    match verify(source_path, manifest) {
        Ok(()) => Ok(()),
        Err(error) => match crate::opencode::restore_file(backup_path, source_path) {
            Ok(()) => Err(format!("verification failed: {error}; backup restored")),
            Err(restore_error) => Err(format!(
                "verification failed: {error}; rollback failed: {restore_error}"
            )),
        },
    }
}

pub fn restore_backup(backup_path: &Path, target_path: &Path) -> Result<(), String> {
    let backup = std::fs::read_to_string(backup_path)
        .map_err(|error| format!("Codex backup is invalid: {error}"))?;
    parse(&backup).map_err(|error| format!("Codex backup is invalid: {error}"))?;
    crate::opencode::restore_file(backup_path, target_path)
}

fn validate_manifest(manifest: &Manifest) -> Result<(), String> {
    manifest.validate().map_err(|errors| {
        format!(
            "manifest is invalid:\n{}",
            errors
                .into_iter()
                .map(|error| format!("- {error}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

fn locate_tables(lines: &[String]) -> Vec<Table> {
    let mut tables = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some(name) = table_header(line) else {
            continue;
        };
        let end = lines
            .iter()
            .enumerate()
            .skip(index + 1)
            .find_map(|(next, line)| table_header(line).map(|_| next))
            .unwrap_or(lines.len());
        tables.push(Table {
            name,
            lines: index..end,
        });
    }
    tables
}

fn table_header(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') || trimmed.starts_with("[[") {
        return None;
    }
    Some(trimmed[1..trimmed.len() - 1].trim().to_string())
}

fn provider_id(table: &str) -> Option<String> {
    table.strip_prefix("model_providers.").map(unquote_key)
}

fn profile_name_of(table: &str) -> Option<String> {
    table.strip_prefix("profiles.").map(unquote_key)
}

fn unquote_key(value: &str) -> String {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value)
        .to_string()
}

fn parse_table(
    lines: &[String],
    table: &Table,
) -> Result<(Map<String, Value>, Vec<String>), String> {
    let mut values = Map::new();
    let mut unknown = Vec::new();
    for line in &lines[table.lines.start + 1..table.lines.end] {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, raw_value)) = trimmed.split_once('=') else {
            unknown.push(line.clone());
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            unknown.push(line.clone());
            continue;
        }
        values.insert(
            key.trim_matches('"').to_string(),
            parse_value(raw_value.trim()),
        );
    }
    Ok((values, unknown))
}

fn profiles_for_provider(
    lines: &[String],
    tables: &[Table],
    provider: &str,
) -> Result<Vec<Value>, String> {
    let mut models = Vec::new();
    for table in tables {
        if profile_name_of(&table.name).is_none() {
            continue;
        }
        let (values, _) = parse_table(lines, table)?;
        if values
            .get("model_provider")
            .and_then(value_as_string)
            .as_deref()
            == Some(provider)
        {
            if let Some(model) = values.get("model").and_then(value_as_string) {
                models.push(json!({ "id": model }));
            }
        }
    }
    Ok(models)
}

fn parse_value(raw: &str) -> Value {
    let value = raw.trim();
    if value == "true" {
        return Value::Bool(true);
    }
    if value == "false" {
        return Value::Bool(false);
    }
    if let Ok(number) = value.parse::<i64>() {
        return Value::Number(number.into());
    }
    if value.starts_with('[') && value.ends_with(']') {
        return Value::Array(
            value[1..value.len() - 1]
                .split(',')
                .filter(|item| !item.trim().is_empty())
                .map(|item| parse_value(item.trim()))
                .collect(),
        );
    }
    Value::String(unquote_value(value))
}

fn unquote_value(value: &str) -> String {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        let value = &value[1..value.len() - 1];
        return value
            .replace("\\n", "\n")
            .replace("\\t", "\t")
            .replace("\\r", "\r")
            .replace("\\\"", "\"")
            .replace("\\\\", "\\");
    }
    value.to_string()
}

fn toml_value(value: &Value) -> String {
    match value {
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::Array(values) => format!(
            "[{}]",
            values.iter().map(toml_value).collect::<Vec<_>>().join(", ")
        ),
        Value::String(value) => format!(
            "\"{}\"",
            value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
        ),
        _ => format!("\"{}\"", value),
    }
}

fn toml_key(value: &str) -> String {
    if !value.is_empty()
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
    {
        value.to_string()
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn render_provider(
    id: &str,
    provider: &Map<String, Value>,
    unknown: Option<&Vec<String>>,
) -> Vec<String> {
    let mut lines = vec![format!("[model_providers.{}]", toml_key(id))];
    for key in ["name", "base_url", "env_key", "wire_api"] {
        if let Some(value) = provider.get(key) {
            lines.push(format!("{key} = {}", toml_value(value)));
        }
    }
    for (key, value) in provider {
        if matches!(
            key.as_str(),
            "name" | "base_url" | "env_key" | "wire_api" | "models"
        ) {
            continue;
        }
        lines.push(format!("{key} = {}", toml_value(value)));
    }
    if let Some(unknown) = unknown {
        lines.extend(unknown.iter().cloned());
    }
    lines
}

fn value_as_string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn slug(value: &str) -> String {
    let mut result = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
            result.push(character);
        } else if !result.ends_with('-') {
            result.push('-');
        }
    }
    let result = result.trim_matches('-').to_string();
    if result.is_empty() {
        "model".to_string()
    } else {
        result
    }
}

fn normalize_provider(value: &Value) -> Value {
    let Some(object) = value.as_object() else {
        return value.clone();
    };
    let mut normalized = object.clone();
    normalized.insert(
        "models".to_string(),
        Value::Array(
            object
                .get("models")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|model| {
                    model
                        .get("id")
                        .and_then(value_as_string)
                        .map(|id| json!({ "id": id }))
                })
                .collect(),
        ),
    );
    Value::Object(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(api: &str, id: &str, models: &str) -> Manifest {
        Manifest::from_yaml(&format!(
            "version: 1\nproviders:\n  {id}:\n    key: env:TEST_CODEX_KEY\n    targets: [codex]\n    api: {api}\n    baseURL: https://relay.example/v1\n    models:\n{models}"
        ))
        .expect("Codex manifest should parse")
    }

    #[test]
    fn renders_provider_and_profiles_without_touching_user_tables() {
        let raw = "model = \"gpt-5.5\"\napproval_policy = \"on-request\"\n\n[model_providers.openai]\nname = \"OpenAI\"\nenv_key = \"OPENAI_API_KEY\"\n\n";
        let state = parse(raw).expect("Codex fixture should parse");
        let manifest = manifest(
            "openai-responses",
            "relay",
            "      - id: m-one\n        name: One\n      - id: m-two\n        name: Two\n",
        );
        let desired = desired_providers(&manifest, &state).expect("desired config should build");
        let rendered = render(&state, &desired).expect("Codex config should render");
        assert!(rendered.raw.contains("[model_providers.openai]"));
        assert!(rendered.raw.contains("[model_providers.relay]"));
        assert!(rendered.raw.contains("[profiles.relay-m-one]"));
        assert!(rendered.raw.contains("model_provider = \"relay\""));
        assert!(rendered.raw.contains("approval_policy = \"on-request\""));
    }

    #[test]
    fn single_model_profile_uses_provider_name() {
        assert_eq!(profile_name("solo", "model-a", 1), "solo");
        assert_eq!(profile_name("solo", "model/a", 2), "solo-model-a");
    }

    #[test]
    fn rejects_reserved_ids_and_non_responses_api() {
        let reserved = manifest(
            "openai-responses",
            "openai",
            "      - id: m\n        name: M\n",
        );
        assert!(desired_providers(&reserved, &parse("").unwrap()).is_err());
        let unsupported = manifest(
            "openai-completions",
            "relay",
            "      - id: m\n        name: M\n",
        );
        assert!(desired_providers(&unsupported, &parse("").unwrap()).is_err());
    }
}
