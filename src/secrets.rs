use crate::config::Manifest;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretStatus {
    pub provider_id: String,
    pub name: String,
    pub channel: String,
    pub target_references: BTreeMap<String, String>,
    pub target_ready: BTreeMap<String, bool>,
    pub secrets_file_entry: bool,
    pub secrets_file_filled: bool,
    pub environment_present: bool,
    pub opencode_ready: Option<bool>,
    pub dsh_ready: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretCheckReport {
    pub secrets_file_present: bool,
    pub rows: Vec<SecretStatus>,
    pub warnings: Vec<String>,
}

pub struct CheckOptions<'a> {
    pub secrets_file: &'a Path,
    pub keys_dir: Option<&'a Path>,
    pub dsh_root: Option<&'a Path>,
    pub environment_names: &'a BTreeSet<String>,
}

pub fn check_manifest(
    manifest: &Manifest,
    options: CheckOptions<'_>,
) -> Result<SecretCheckReport, String> {
    let secrets_file_present = options.secrets_file.is_file();
    let mut warnings = Vec::new();
    let secret_names = if secrets_file_present {
        parse_secret_names(
            &std::fs::read_to_string(options.secrets_file)
                .map_err(|error| format!("failed to read secrets file: {error}"))?,
        )
    } else {
        warnings.push("secrets.env is missing".to_string());
        BTreeMap::new()
    };

    let dsh_env_names = options
        .dsh_root
        .map(|root| read_name_file(&root.join(".env")))
        .transpose()?
        .unwrap_or_default();
    let dsh_credential_names = options
        .dsh_root
        .map(|root| read_credential_names(&root.join(".credentials.yaml")))
        .transpose()?
        .unwrap_or_default();

    let mut rows = Vec::with_capacity(manifest.providers.len());
    for (id, provider) in &manifest.providers {
        let (channel, name) = parse_reference(provider.key_for_target(""))
            .ok_or_else(|| format!("provider '{id}' has an invalid key reference"))?;

        if !is_valid_name(name) {
            return Err(format!("provider '{id}' has an invalid key reference name"));
        }

        let source_filled = secret_names.get(name).copied().unwrap_or(false);
        let environment_present = options.environment_names.contains(name);
        let mut target_references = BTreeMap::new();
        let mut target_ready = BTreeMap::new();
        for target in &provider.targets {
            let reference = provider.key_for_target(target);
            let (target_channel, target_name) = parse_reference(reference)
                .ok_or_else(|| format!("provider '{id}' has an invalid key reference"))?;
            if !is_valid_name(target_name) {
                return Err(format!("provider '{id}' has an invalid key reference name"));
            }
            let ready = if target == "opencode" && target_channel == "env" {
                options.environment_names.contains(target_name)
            } else if target == "opencode" && target_channel == "file" {
                options
                    .keys_dir
                    .is_some_and(|directory| directory.join(target_name).is_file())
            } else {
                options.environment_names.contains(target_name)
                    || dsh_env_names.contains(target_name)
                    || dsh_credential_names.contains(target_name)
            };
            target_references.insert(target.clone(), reference.to_string());
            target_ready.insert(target.clone(), ready);
        }

        if secret_names.contains_key(name) && dsh_credential_names.contains(name) {
            warnings.push(format!(
                "{name} is referenced by both secrets.env and dsh credentials"
            ));
        }

        let opencode_ready = target_ready.get("opencode").copied();
        let dsh_ready = target_ready.get("dsh").copied();

        rows.push(SecretStatus {
            provider_id: id.clone(),
            name: name.to_string(),
            channel: channel.to_string(),
            target_references,
            target_ready,
            secrets_file_entry: secret_names.contains_key(name),
            secrets_file_filled: source_filled,
            environment_present,
            opencode_ready,
            dsh_ready,
        });
    }

    Ok(SecretCheckReport {
        secrets_file_present,
        rows,
        warnings,
    })
}

fn parse_reference(reference: &str) -> Option<(&str, &str)> {
    reference
        .strip_prefix("env:")
        .map(|name| ("env", name))
        .or_else(|| reference.strip_prefix("file:").map(|name| ("file", name)))
}

fn parse_secret_names(contents: &str) -> BTreeMap<String, bool> {
    let mut names = BTreeMap::new();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if !is_valid_name(name) {
            continue;
        }
        names.insert(name.to_string(), value_is_filled(value));
    }
    names
}

fn value_is_filled(value: &str) -> bool {
    let value = value.trim();
    let value = if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    };
    !value.is_empty()
}

fn read_name_file(path: &Path) -> Result<BTreeSet<String>, String> {
    if !path.exists() {
        return Ok(BTreeSet::new());
    }
    let contents = std::fs::read_to_string(path)
        .map_err(|error| format!("failed to read dsh environment file: {error}"))?;
    Ok(parse_name_lines(&contents))
}

fn read_credential_names(path: &Path) -> Result<BTreeSet<String>, String> {
    if !path.exists() {
        return Ok(BTreeSet::new());
    }
    let contents = std::fs::read_to_string(path)
        .map_err(|error| format!("failed to read dsh credentials file: {error}"))?;
    let document: Value = serde_yaml::from_str(&contents).map_err(|_| {
        "could not parse dsh credentials file; credential status is unknown".to_string()
    })?;
    let Some(refs) = mapping_value(&document, "refs").and_then(Value::as_mapping) else {
        return Ok(BTreeSet::new());
    };
    Ok(refs
        .keys()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect())
}

fn parse_name_lines(contents: &str) -> BTreeSet<String> {
    contents
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (name, _) = line.split_once('=')?;
            let name = name.trim();
            is_valid_name(name).then(|| name.to_string())
        })
        .collect()
}

fn mapping_value<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_mapping()?.get(Value::String(key.to_string()))
}

fn is_valid_name(name: &str) -> bool {
    let mut characters = name.chars();
    matches!(characters.next(), Some('A'..='Z' | 'a'..='z' | '_'))
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn process_environment_names() -> BTreeSet<String> {
    std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect()
}

pub fn process_environment_names_for_cli() -> BTreeSet<String> {
    process_environment_names()
}

#[cfg(test)]
mod tests {
    use super::{CheckOptions, check_manifest};
    use crate::config::Manifest;
    use std::collections::BTreeSet;
    use std::path::Path;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "llm-config-rs-secrets-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock should be after Unix epoch")
                .as_nanos()
        ))
    }

    fn sample_manifest() -> Manifest {
        Manifest::from_yaml(
            r#"
version: 1
providers:
  env-provider:
    key: env:TEST_ENV_KEY
    targets: [dsh]
    api: openai-completions
    baseURL: https://env.example.invalid
    models:
      - id: test
        name: Test
  file-provider:
    key: file:TEST_FILE_KEY
    targets: [opencode, dsh]
    api: openai-completions
    baseURL: https://file.example.invalid
    models:
      - id: test
        name: Test
"#,
        )
        .expect("manifest should parse")
    }

    #[test]
    fn checks_reference_sources_without_returning_secret_values() {
        let directory = temp_dir("coverage");
        let secrets_path = directory.join("secrets.env");
        let keys_dir = directory.join("keys");
        let dsh_root = directory.join("dsh");
        std::fs::create_dir_all(&keys_dir).expect("key directory should be created");
        std::fs::create_dir_all(&dsh_root).expect("dsh directory should be created");
        std::fs::write(
            &secrets_path,
            "TEST_ENV_KEY=PLACEHOLDER_ENV_VALUE\nTEST_FILE_KEY=PLACEHOLDER_FILE_VALUE\n",
        )
        .expect("secrets file should be written");
        std::fs::write(keys_dir.join("TEST_FILE_KEY"), "PLACEHOLDER_KEY_FILE_VALUE")
            .expect("key file should be written");
        std::fs::write(
            dsh_root.join(".credentials.yaml"),
            "refs:\n  TEST_FILE_KEY: PLACEHOLDER_CREDENTIAL_VALUE\n",
        )
        .expect("credentials file should be written");
        let environment_names = BTreeSet::from(["TEST_ENV_KEY".to_string()]);
        let manifest = sample_manifest();

        let report = check_manifest(
            &manifest,
            CheckOptions {
                secrets_file: &secrets_path,
                keys_dir: Some(&keys_dir),
                dsh_root: Some(&dsh_root),
                environment_names: &environment_names,
            },
        )
        .expect("check should succeed");

        assert_eq!(report.rows.len(), 2);
        let env_row = report
            .rows
            .iter()
            .find(|row| row.name == "TEST_ENV_KEY")
            .expect("env row should exist");
        assert!(env_row.secrets_file_filled);
        assert!(env_row.environment_present);
        assert_eq!(env_row.dsh_ready, Some(true));
        let file_row = report
            .rows
            .iter()
            .find(|row| row.name == "TEST_FILE_KEY")
            .expect("file row should exist");
        assert_eq!(file_row.opencode_ready, Some(true));
        assert_eq!(file_row.dsh_ready, Some(true));
        let diagnostic = format!("{report:?}");
        assert!(!diagnostic.contains("PLACEHOLDER_"));

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn distinguishes_missing_and_empty_secret_entries() {
        let directory = temp_dir("empty");
        std::fs::create_dir_all(&directory).expect("directory should be created");
        let secrets_path = directory.join("secrets.env");
        std::fs::write(&secrets_path, "TEST_ENV_KEY=\n").expect("secrets file should be written");
        let manifest = sample_manifest();
        let environment_names = BTreeSet::new();

        let report = check_manifest(
            &manifest,
            CheckOptions {
                secrets_file: &secrets_path,
                keys_dir: None,
                dsh_root: None,
                environment_names: &environment_names,
            },
        )
        .expect("check should succeed");
        let env_row = report
            .rows
            .iter()
            .find(|row| row.name == "TEST_ENV_KEY")
            .expect("env row should exist");
        let file_row = report
            .rows
            .iter()
            .find(|row| row.name == "TEST_FILE_KEY")
            .expect("file row should exist");

        assert!(env_row.secrets_file_entry);
        assert!(!env_row.secrets_file_filled);
        assert!(!file_row.secrets_file_entry);
        assert_eq!(file_row.opencode_ready, Some(false));

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_invalid_reference_names_without_echoing_values() {
        let mut manifest = sample_manifest();
        manifest
            .providers
            .get_mut("env-provider")
            .expect("provider should exist")
            .key = "env:BAD-NAME".to_string();
        let empty = BTreeSet::new();

        let error = check_manifest(
            &manifest,
            CheckOptions {
                secrets_file: Path::new("missing-secrets.env"),
                keys_dir: None,
                dsh_root: None,
                environment_names: &empty,
            },
        )
        .expect_err("invalid key reference name should fail");

        assert_eq!(
            error,
            "provider 'env-provider' has an invalid key reference name"
        );
    }
}
