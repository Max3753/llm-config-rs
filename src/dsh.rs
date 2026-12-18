use crate::config::{Manifest, Provider};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

pub const TARGET: &str = "dsh";
pub const ENTRY_ID: &str = "llm-pi-ai";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderBlock {
    pub name: String,
    pub lines: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvidersKey {
    pub line: usize,
    pub property_indent: usize,
    pub child_indent: usize,
}

#[derive(Debug, Clone)]
pub struct DshState {
    pub raw: String,
    pub lines: Vec<String>,
    pub entry_lines: Range<usize>,
    pub providers_key: ProvidersKey,
    pub blocks: Vec<ProviderBlock>,
    pub current: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderResult {
    pub raw: String,
    pub replaced: Vec<String>,
    pub added: Vec<String>,
}

pub fn read(path: &Path) -> Result<DshState, String> {
    let raw = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse(&raw)
}

pub fn parse(raw: &str) -> Result<DshState, String> {
    if raw.contains("\r\n") {
        return Err("CRLF detected in target file (LF expected)".to_string());
    }
    if raw.starts_with('\u{feff}') {
        return Err("BOM detected in target file".to_string());
    }

    let lines: Vec<String> = raw.split('\n').map(str::to_string).collect();
    let entry_lines = locate_entry(&lines)?;
    let providers_key = locate_providers_key(&lines, &entry_lines)?;
    let blocks = enumerate_blocks(&lines, &providers_key, entry_lines.end);
    let current = parse_current_providers(raw)?;

    Ok(DshState {
        raw: raw.to_string(),
        lines,
        entry_lines,
        providers_key,
        blocks,
        current,
    })
}

pub fn desired_provider(provider: &Provider, existing: Option<&Value>) -> Result<Value, String> {
    let key = provider
        .key
        .strip_prefix("env:")
        .or_else(|| provider.key.strip_prefix("file:"))
        .unwrap_or(&provider.key);
    if key.trim().is_empty() {
        return Err("key must not be empty".to_string());
    }

    let mut desired = Mapping::new();
    desired.insert(
        Value::String("apiKeyEnv".to_string()),
        Value::String(key.to_string()),
    );
    if provider.preset.is_none() {
        let api = provider
            .api
            .ok_or_else(|| "provider is missing api".to_string())?;
        let base_url = provider
            .base_url
            .as_ref()
            .ok_or_else(|| "provider is missing baseURL".to_string())?;
        desired.insert(
            Value::String("api".to_string()),
            serde_yaml::to_value(api).map_err(|error| error.to_string())?,
        );
        desired.insert(
            Value::String("baseURL".to_string()),
            Value::String(
                provider
                    .base_url_by_target
                    .get(TARGET)
                    .unwrap_or(base_url)
                    .clone(),
            ),
        );
    }
    desired.insert(
        Value::String("models".to_string()),
        serde_yaml::to_value(&provider.models).map_err(|error| error.to_string())?,
    );

    if let Some(existing) = existing.and_then(Value::as_mapping) {
        for (key, value) in existing {
            if !desired.contains_key(key) {
                desired.insert(key.clone(), value.clone());
            }
        }
    }

    Ok(Value::Mapping(desired))
}

pub fn desired_providers(
    manifest: &Manifest,
    state: &DshState,
) -> Result<BTreeMap<String, Value>, String> {
    manifest
        .providers
        .iter()
        .filter(|(_, provider)| provider.targets.iter().any(|target| target == TARGET))
        .map(|(id, provider)| {
            desired_provider(provider, state.current.get(id)).map(|value| (id.clone(), value))
        })
        .collect()
}

pub fn render(state: &DshState, managed: &BTreeMap<String, Value>) -> Result<RenderResult, String> {
    let block_by_name: BTreeMap<&str, &ProviderBlock> = state
        .blocks
        .iter()
        .map(|block| (block.name.as_str(), block))
        .collect();
    let mut replacements = Vec::new();
    let mut additions = Vec::new();

    for (name, value) in managed {
        if let Some(block) = block_by_name.get(name.as_str()) {
            replacements.push((name.as_str(), block.lines.clone(), value));
        } else if state.current.contains_key(name) {
            return Err(format!(
                "dsh: managed provider '{name}' exists in the file but has no locatable block"
            ));
        } else {
            additions.push((name.as_str(), value));
        }
    }

    let mut lines = state.lines.clone();
    replacements.sort_by_key(|(_, range, _)| range.start);
    for (_, range, value) in replacements.iter().rev() {
        let block_name = &lines[range.start]
            .trim_start()
            .strip_suffix(':')
            .ok_or_else(|| "dsh: provider block has an invalid name".to_string())?;
        let rendered = render_block(block_name, value, state.providers_key.child_indent)?;
        lines.splice(range.clone(), rendered);
    }

    if !additions.is_empty() {
        let entry_lines = locate_entry(&lines)?;
        let providers_key = locate_providers_key(&lines, &entry_lines)?;
        let blocks = enumerate_blocks(&lines, &providers_key, entry_lines.end);
        let insert_at = blocks
            .last()
            .map(|block| block.lines.end)
            .unwrap_or(providers_key.line + 1);
        let mut rendered = Vec::new();
        for (name, value) in additions {
            rendered.extend(render_block(name, value, providers_key.child_indent)?);
        }
        lines.splice(insert_at..insert_at, rendered);
    }

    Ok(RenderResult {
        raw: lines.join("\n"),
        replaced: replacements
            .into_iter()
            .map(|(name, _, _)| name.to_string())
            .collect(),
        added: managed
            .keys()
            .filter(|name| !block_by_name.contains_key(name.as_str()))
            .cloned()
            .collect(),
    })
}

pub fn apply_manifest(
    source_path: &Path,
    backup_path: &Path,
    prepared_path: &Path,
    manifest: &Manifest,
) -> Result<(), String> {
    manifest.validate().map_err(|errors| {
        format!(
            "manifest is invalid:\n{}",
            errors
                .into_iter()
                .map(|error| format!("- {error}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    })?;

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

    match verify_applied(source_path, manifest) {
        Ok(()) => Ok(()),
        Err(verify_error) => match crate::opencode::restore_file(backup_path, source_path) {
            Ok(()) => Err(format!(
                "verification failed: {verify_error}; backup restored"
            )),
            Err(restore_error) => Err(format!(
                "verification failed: {verify_error}; rollback failed: {restore_error}"
            )),
        },
    }
}

pub fn verify_applied(path: &Path, manifest: &Manifest) -> Result<(), String> {
    let state = read(path)?;
    let desired = desired_providers(manifest, &state)?;

    for (id, expected) in desired {
        match state.current.get(&id) {
            None => return Err(format!("applied dsh config missing provider '{id}'")),
            Some(actual) if actual != &expected => {
                return Err(format!(
                    "applied dsh config provider '{id}' does not match desired configuration"
                ));
            }
            Some(_) => {}
        }
    }

    Ok(())
}

pub fn restore_backup(backup_path: &Path, target_path: &Path) -> Result<(), String> {
    let backup_contents =
        std::fs::read(backup_path).map_err(|error| format!("dsh backup is invalid: {error}"))?;
    parse(
        std::str::from_utf8(&backup_contents)
            .map_err(|error| format!("dsh backup is invalid UTF-8: {error}"))?,
    )
    .map_err(|error| format!("dsh backup is invalid: {error}"))?;

    crate::opencode::ensure_target_writable(target_path)?;
    let resolved_backup = std::fs::canonicalize(backup_path)
        .map_err(|error| format!("failed to resolve backup path: {error}"))?;
    let resolved_target = std::fs::canonicalize(target_path)
        .map_err(|error| format!("failed to resolve target path: {error}"))?;

    if resolved_backup == resolved_target {
        return Err("backup and target paths must be different".to_string());
    }

    crate::opencode::replace_file_atomically(target_path, &backup_contents)?;
    let target_contents = std::fs::read(target_path).map_err(|error| error.to_string())?;
    parse(std::str::from_utf8(&target_contents).map_err(|error| error.to_string())?)
        .map_err(|error| format!("restored dsh config is invalid: {error}"))?;

    Ok(())
}

fn render_block(name: &str, value: &Value, child_indent: usize) -> Result<Vec<String>, String> {
    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String(name.to_string()), value.clone());
    let rendered = serde_yaml::to_string(&Value::Mapping(wrapper))
        .map_err(|error| format!("dsh provider could not be rendered: {error}"))?;
    let lines: Vec<String> = rendered
        .trim_end_matches('\n')
        .split('\n')
        .map(str::to_string)
        .collect();
    Ok(indent_yaml_sequences(&lines)
        .into_iter()
        .map(|line| format!("{}{}", " ".repeat(child_indent), line))
        .collect())
}

fn indent_yaml_sequences(lines: &[String]) -> Vec<String> {
    let mut result = lines.to_vec();
    let mut index = 1;

    while index < result.len() {
        let current = &result[index];
        let previous = &result[index - 1];
        let current_indent = indent(current);
        let previous_indent = indent(previous);

        if current.trim_start().starts_with("- ")
            && current_indent == previous_indent
            && previous.trim_end().ends_with(':')
        {
            let sequence_indent = current_indent;
            let mut end = index;
            while end < result.len() {
                let line = &result[end];
                if end > index
                    && indent(line) <= sequence_indent
                    && !line.trim_start().starts_with("- ")
                {
                    break;
                }
                end += 1;
            }

            for line in result.iter_mut().take(end).skip(index) {
                *line = format!("  {line}");
            }
            index = end;
        } else {
            index += 1;
        }
    }

    result
}

fn locate_entry(lines: &[String]) -> Result<Range<usize>, String> {
    let matching: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            line.strip_prefix("- id:")
                .is_some_and(|id| id.trim() == ENTRY_ID)
                .then_some(index)
        })
        .collect();

    let start = match matching.as_slice() {
        [] => return Err(format!("entry '{ENTRY_ID}' not found")),
        [start] => *start,
        _ => return Err(format!("entry '{ENTRY_ID}' is duplicated")),
    };

    let end = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .find_map(|(index, line)| is_root_sequence_item(line).then_some(index))
        .unwrap_or(lines.len());

    Ok(start..end)
}

fn locate_providers_key(
    lines: &[String],
    entry_lines: &Range<usize>,
) -> Result<ProvidersKey, String> {
    let config_lines: Vec<usize> = lines[entry_lines.clone()]
        .iter()
        .enumerate()
        .filter_map(|(offset, line)| {
            (indent(line) == 2 && line.trim() == "config:").then_some(entry_lines.start + offset)
        })
        .collect();

    let config_line = match config_lines.as_slice() {
        [] => return Err("config: key not found in dsh entry".to_string()),
        [line] => *line,
        _ => return Err("config: key is duplicated in dsh entry".to_string()),
    };
    let config_indent = indent(&lines[config_line]);

    let matches: Vec<(usize, usize)> = lines[entry_lines.clone()]
        .iter()
        .enumerate()
        .filter_map(|(offset, line)| {
            let line_indent = indent(line);
            (line_indent == config_indent + 2 && line.trim() == "providers:")
                .then_some((entry_lines.start + offset, line_indent))
        })
        .collect();

    let (line, property_indent) = match matches.as_slice() {
        [] => return Err("providers: key not found in dsh entry".to_string()),
        [found] => *found,
        _ => return Err("providers: key is duplicated in dsh entry".to_string()),
    };

    Ok(ProvidersKey {
        line,
        property_indent,
        child_indent: property_indent + 2,
    })
}

fn enumerate_blocks(
    lines: &[String],
    providers_key: &ProvidersKey,
    entry_end: usize,
) -> Vec<ProviderBlock> {
    let mut blocks = Vec::new();
    let mut index = providers_key.line + 1;

    while index < entry_end {
        let line = &lines[index];
        if is_blank_or_comment(line) {
            index += 1;
            continue;
        }

        let line_indent = indent(line);
        if line_indent < providers_key.child_indent {
            break;
        }

        if line_indent == providers_key.child_indent {
            if let Some(name) = provider_block_name(line) {
                let mut end = entry_end;
                for (candidate_index, candidate) in
                    lines.iter().enumerate().take(entry_end).skip(index + 1)
                {
                    if is_blank_or_comment(candidate) {
                        continue;
                    }
                    if indent(candidate) <= providers_key.child_indent {
                        end = candidate_index;
                        break;
                    }
                }
                blocks.push(ProviderBlock {
                    name: name.to_string(),
                    lines: index..end,
                });
            }
        }

        index += 1;
    }

    blocks
}

fn parse_current_providers(raw: &str) -> Result<BTreeMap<String, Value>, String> {
    let document: Value = serde_yaml::from_str(raw)
        .map_err(|error| format!("dsh YAML could not be parsed: {error}"))?;
    let entries = document
        .as_sequence()
        .ok_or_else(|| "dsh config must be a top-level YAML sequence".to_string())?;
    let entry = entries
        .iter()
        .find(|entry| mapping_string(entry, "id").as_deref() == Some(ENTRY_ID))
        .ok_or_else(|| format!("entry '{ENTRY_ID}' not found in parsed dsh config"))?;
    let config = mapping_value(entry, "config")
        .ok_or_else(|| "config: key not found in parsed dsh entry".to_string())?;
    let providers = mapping_value(config, "providers")
        .ok_or_else(|| "providers: key not found in parsed dsh entry".to_string())?;
    let providers = providers
        .as_mapping()
        .ok_or_else(|| "dsh config.providers must be a mapping".to_string())?;

    providers
        .iter()
        .map(|(key, value)| {
            key.as_str()
                .map(|name| (name.to_string(), value.clone()))
                .ok_or_else(|| "dsh provider IDs must be strings".to_string())
        })
        .collect()
}

fn mapping_value<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_mapping()?.get(Value::String(key.to_string()))
}

fn mapping_string(value: &Value, key: &str) -> Option<String> {
    mapping_value(value, key)?.as_str().map(str::to_string)
}

fn provider_block_name(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let name = trimmed.strip_suffix(':')?;
    (!name.is_empty() && !name.starts_with('#')).then_some(name)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn is_blank_or_comment(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty() || trimmed.starts_with('#')
}

fn is_root_sequence_item(line: &str) -> bool {
    line.starts_with("- ")
        && line[2..]
            .chars()
            .next()
            .is_some_and(|character| !character.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::{
        ENTRY_ID, apply_manifest, desired_provider, parse, render, restore_backup, verify_applied,
    };
    use crate::config::Manifest;
    use serde_yaml::Value;
    use std::collections::BTreeMap;

    const FIXTURE: &str = include_str!("../tests/fixtures/dsh-profile.yaml");

    #[test]
    fn parses_dsh_entry_and_provider_blocks_without_changing_source() {
        let state = parse(FIXTURE).expect("fixture should parse");

        assert_eq!(state.raw, FIXTURE);
        assert_eq!(
            state.lines[state.entry_lines.start],
            format!("- id: {ENTRY_ID}")
        );
        assert_eq!(state.providers_key.property_indent, 4);
        assert_eq!(state.providers_key.child_indent, 6);
        assert_eq!(state.blocks.len(), 2);
        assert_eq!(state.blocks[0].name, "managed-provider");
        assert_eq!(state.blocks[1].name, "user-provider");
        assert!(state.current.contains_key("managed-provider"));
        assert!(state.current.contains_key("user-provider"));
        assert!(matches!(
            state.current.get("managed-provider"),
            Some(Value::Mapping(_))
        ));
    }

    #[test]
    fn rejects_crlf_target_files() {
        let raw = FIXTURE.replace('\n', "\r\n");

        assert_eq!(
            parse(&raw).expect_err("CRLF should be rejected"),
            "CRLF detected in target file (LF expected)"
        );
    }

    #[test]
    fn rejects_bom_target_files() {
        let raw = format!("\u{feff}{FIXTURE}");

        assert_eq!(
            parse(&raw).expect_err("BOM should be rejected"),
            "BOM detected in target file"
        );
    }

    #[test]
    fn rejects_missing_dsh_entry() {
        let raw = FIXTURE.replace("- id: llm-pi-ai", "- id: another-entry");

        assert_eq!(
            parse(&raw).expect_err("missing entry should be rejected"),
            "entry 'llm-pi-ai' not found"
        );
    }

    #[test]
    fn rejects_dsh_entry_without_providers_key() {
        let raw = FIXTURE.replace("    providers:\n", "    models:\n");

        assert_eq!(
            parse(&raw).expect_err("missing providers key should be rejected"),
            "providers: key not found in dsh entry"
        );
    }

    #[test]
    fn rejects_duplicate_config_keys_in_dsh_entry() {
        let raw = FIXTURE.replace(
            "  name: test dsh profile\n  config:",
            "  config:\n    enabled: true\n  config:",
        );

        assert_eq!(
            parse(&raw).expect_err("duplicate config keys should be rejected"),
            "config: key is duplicated in dsh entry"
        );
    }

    #[test]
    fn desired_provider_maps_key_and_target_url_while_preserving_unknown_fields() {
        let manifest = Manifest::from_yaml(
            r#"
version: 1
providers:
  managed-provider:
    key: file:TEST_DSH_API_KEY
    targets:
      - dsh
    api: anthropic-messages
    baseURL: https://api.example.invalid/default
    baseURLByTarget:
      dsh: https://api.example.invalid/dsh
    models:
      - id: test-model
        name: Test Model
"#,
        )
        .expect("manifest should parse");
        let provider = manifest
            .find_provider("managed-provider")
            .expect("provider should exist");
        let existing: Value = serde_yaml::from_str(
            r#"apiKeyEnv: OLD_KEY
legacyField: preserve-me
"#,
        )
        .expect("existing provider should parse");

        let desired = desired_provider(provider, Some(&existing)).expect("conversion should work");
        let mapping = desired
            .as_mapping()
            .expect("desired provider should be a mapping");

        assert_eq!(
            mapping[Value::String("apiKeyEnv".to_string())],
            "TEST_DSH_API_KEY"
        );
        assert_eq!(
            mapping[Value::String("baseURL".to_string())],
            "https://api.example.invalid/dsh"
        );
        assert_eq!(
            mapping[Value::String("legacyField".to_string())],
            "preserve-me"
        );
    }

    #[test]
    fn render_replaces_managed_block_and_adds_new_provider_without_rewriting_other_bytes() {
        let state = parse(FIXTURE).expect("fixture should parse");
        let manifest = Manifest::from_yaml(
            r#"
version: 1
providers:
  managed-provider:
    key: env:NEW_DSH_API_KEY
    targets:
      - dsh
    api: openai-completions
    baseURL: https://api.example.invalid/new
    models:
      - id: new-model
        name: New Model
  added-provider:
    key: file:ADDED_DSH_API_KEY
    targets:
      - dsh
    api: openai-completions
    baseURL: https://added.example.invalid
    models:
      - id: added-model
        name: Added Model
"#,
        )
        .expect("manifest should parse");
        let managed = super::desired_providers(&manifest, &state).expect("conversion should work");

        let rendered = render(&state, &managed).expect("render should work");

        assert_eq!(rendered.replaced, vec!["managed-provider"]);
        assert_eq!(rendered.added, vec!["added-provider"]);
        assert!(rendered.raw.contains("apiKeyEnv: NEW_DSH_API_KEY"));
        assert!(rendered.raw.contains("apiKeyEnv: ADDED_DSH_API_KEY"));
        assert!(
            rendered
                .raw
                .contains("# Profile-level settings outside the llm-pi-ai entry remain unmanaged.")
        );
        assert!(
            rendered.raw.contains(
                "# This comment is part of the fixture and must remain available verbatim."
            )
        );
        assert!(
            rendered
                .raw
                .contains("profileMetadata:\n    note: not managed by llm-config")
        );
        assert!(
            rendered
                .raw
                .contains("user-provider:\n        apiKeyEnv: TEST_USER_API_KEY")
        );
    }

    #[test]
    fn render_rejects_existing_provider_without_locatable_block() {
        let raw = FIXTURE.replace(
            "      user-provider:\n        apiKeyEnv: TEST_USER_API_KEY\n        model: test-model",
            "      user-provider: {apiKeyEnv: TEST_USER_API_KEY}",
        );
        let state = parse(&raw).expect("fixture should parse");
        let mut managed = BTreeMap::new();
        managed.insert(
            "user-provider".to_string(),
            serde_yaml::from_str("{apiKeyEnv: TEST_USER_API_KEY}")
                .expect("provider value should parse"),
        );

        let error = render(&state, &managed).expect_err("unlocatable provider should fail");

        assert!(error.contains("has no locatable block"));
    }

    #[test]
    fn render_matches_javascript_reference_fixture_byte_for_byte() {
        let state = parse(FIXTURE).expect("fixture should parse");
        let manifest = Manifest::from_yaml(include_str!("../tests/fixtures/dsh-only.yaml"))
            .expect("manifest should parse");
        let managed = super::desired_providers(&manifest, &state).expect("conversion should work");
        let rendered = render(&state, &managed).expect("render should work");
        let reference = include_str!("../tests/fixtures/dsh-rendered-reference.yaml");

        assert_eq!(rendered.raw, reference);
    }

    #[test]
    fn apply_manifest_updates_dsh_file_with_backup_and_prepared_output() {
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock should be after Unix epoch")
                .as_nanos()
        );
        let temp_dir = std::env::temp_dir();
        let source_path = temp_dir.join(format!("llm-config-rs-dsh-source-{suffix}.yaml"));
        let backup_path = temp_dir.join(format!("llm-config-rs-dsh-backup-{suffix}.yaml"));
        let prepared_path = temp_dir.join(format!("llm-config-rs-dsh-prepared-{suffix}.yaml"));
        std::fs::write(&source_path, FIXTURE).expect("source should be written");
        let original = std::fs::read(&source_path).expect("source should be readable");
        let manifest = Manifest::from_yaml(include_str!("../tests/fixtures/dsh-only.yaml"))
            .expect("manifest should parse");

        apply_manifest(&source_path, &backup_path, &prepared_path, &manifest)
            .expect("dsh apply should succeed");

        let updated = std::fs::read_to_string(&source_path).expect("updated source should read");
        assert!(updated.contains("dsh-provider:"));
        assert!(updated.contains("apiKeyEnv: TEST_API_KEY"));
        assert!(
            updated
                .contains("# Profile-level settings outside the llm-pi-ai entry remain unmanaged.")
        );
        assert_eq!(
            std::fs::read(&backup_path).expect("backup should read"),
            original
        );
        assert!(prepared_path.exists());
        verify_applied(&source_path, &manifest).expect("updated dsh config should verify");

        let _ = std::fs::remove_file(source_path);
        let _ = std::fs::remove_file(backup_path);
        let _ = std::fs::remove_file(prepared_path);
    }

    #[test]
    fn restore_backup_replaces_dsh_target_with_valid_backup() {
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock should be after Unix epoch")
                .as_nanos()
        );
        let temp_dir = std::env::temp_dir();
        let backup_path = temp_dir.join(format!("llm-config-rs-dsh-restore-backup-{suffix}.yaml"));
        let target_path = temp_dir.join(format!("llm-config-rs-dsh-restore-target-{suffix}.yaml"));
        std::fs::write(&backup_path, FIXTURE).expect("backup should be written");
        std::fs::write(
            &target_path,
            "- id: llm-pi-ai\n  config:\n    providers: {}\n",
        )
        .expect("target should be written");

        restore_backup(&backup_path, &target_path).expect("dsh restore should succeed");

        assert_eq!(
            std::fs::read(&target_path).expect("target should be readable"),
            FIXTURE.as_bytes()
        );

        let _ = std::fs::remove_file(backup_path);
        let _ = std::fs::remove_file(target_path);
    }

    #[test]
    fn restore_backup_rejects_invalid_dsh_backup_without_changing_target() {
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock should be after Unix epoch")
                .as_nanos()
        );
        let temp_dir = std::env::temp_dir();
        let backup_path = temp_dir.join(format!("llm-config-rs-dsh-invalid-backup-{suffix}.yaml"));
        let target_path = temp_dir.join(format!("llm-config-rs-dsh-invalid-target-{suffix}.yaml"));
        let original = b"- id: llm-pi-ai\n  config:\n    providers: {}\n";
        std::fs::write(&backup_path, "not: a dsh profile\n").expect("backup should be written");
        std::fs::write(&target_path, original).expect("target should be written");

        let error = restore_backup(&backup_path, &target_path)
            .expect_err("invalid dsh backup should be rejected");

        assert!(error.contains("dsh backup is invalid"));
        assert_eq!(
            std::fs::read(&target_path).expect("target should be readable"),
            original
        );

        let _ = std::fs::remove_file(backup_path);
        let _ = std::fs::remove_file(target_path);
    }
}
