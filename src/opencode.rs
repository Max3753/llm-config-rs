use serde_json::json;

use crate::config::{ApiKind, Provider};

fn parse_config(contents: &[u8]) -> Result<serde_json::Value, String> {
    let config: serde_json::Value =
        serde_json::from_slice(contents).map_err(|error| error.to_string())?;

    if !config.is_object() {
        return Err("OpenCode config must be an object".to_string());
    }

    Ok(config)
}

pub fn read_config(path: &std::path::Path) -> Result<serde_json::Value, String> {
    let contents = std::fs::read(path).map_err(|error| error.to_string())?;
    parse_config(&contents)
}

pub fn render_config(
    config: &serde_json::Value,
    updates: &serde_json::Map<String, serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let mut rendered = config.clone();

    let providers = rendered
        .get_mut("provider")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| "OpenCode config must contain a provider object".to_string())?;

    for (id, provider) in updates {
        providers.insert(id.clone(), provider.clone());
    }

    Ok(rendered)
}

pub fn write_config(path: &std::path::Path, config: &serde_json::Value) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;

    serde_json::to_writer_pretty(file, config).map_err(|error| error.to_string())
}

pub fn replace_file_atomically(
    target_path: &std::path::Path,
    contents: &[u8],
) -> Result<(), String> {
    replace_file_atomically_with(target_path, contents, replace_path)
}

fn replace_file_atomically_with<F>(
    target_path: &std::path::Path,
    contents: &[u8],
    replace: F,
) -> Result<(), String>
where
    F: FnOnce(&std::path::Path, &std::path::Path) -> Result<(), String>,
{
    let metadata = std::fs::metadata(target_path).map_err(|error| error.to_string())?;
    if metadata.permissions().readonly() {
        return Err("target config is read-only".to_string());
    }

    let target_path = std::fs::canonicalize(target_path).map_err(|error| error.to_string())?;
    let parent = target_path
        .parent()
        .ok_or_else(|| "target config must have a parent directory".to_string())?;
    let permissions = metadata.permissions();
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();

    let (temp_path, mut temp_file) = (0..100)
        .find_map(|attempt| {
            let candidate = parent.join(format!(
                ".llm-config-rs-{}-{timestamp}-{attempt}.tmp",
                std::process::id()
            ));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => Some(Ok((candidate, file))),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(error) => Some(Err(error)),
            }
        })
        .ok_or_else(|| "failed to allocate a temporary target file".to_string())?
        .map_err(|error| error.to_string())?;

    let write_result = (|| {
        use std::io::Write;

        temp_file
            .write_all(contents)
            .map_err(|error| error.to_string())?;
        temp_file.sync_all().map_err(|error| error.to_string())?;
        std::fs::set_permissions(&temp_path, permissions).map_err(|error| error.to_string())
    })();
    drop(temp_file);

    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Err(error) = replace(&temp_path, &target_path) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(error);
    }

    Ok(())
}

#[cfg(windows)]
fn replace_path(
    source_path: &std::path::Path,
    target_path: &std::path::Path,
) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    use std::iter::once;

    let source: Vec<u16> = source_path
        .as_os_str()
        .encode_wide()
        .chain(once(0))
        .collect();
    let target: Vec<u16> = target_path
        .as_os_str()
        .encode_wide()
        .chain(once(0))
        .collect();

    #[link(name = "Kernel32")]
    unsafe extern "system" {
        fn ReplaceFileW(
            replaced_file_name: *const u16,
            replacement_file_name: *const u16,
            backup_file_name: *const u16,
            replace_flags: u32,
            exclude: *mut std::ffi::c_void,
            reserved: *mut std::ffi::c_void,
        ) -> i32;
    }

    // REPLACEFILE_WRITE_THROUGH
    let succeeded = unsafe {
        ReplaceFileW(
            target.as_ptr(),
            source.as_ptr(),
            std::ptr::null(),
            0x0000_0001,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };

    if succeeded == 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_path(
    source_path: &std::path::Path,
    target_path: &std::path::Path,
) -> Result<(), String> {
    std::fs::rename(source_path, target_path).map_err(|error| error.to_string())
}

pub fn read_providers(
    path: &std::path::Path,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let config = read_config(path)?;

    config
        .get("provider")
        .and_then(serde_json::Value::as_object)
        .cloned()
        .ok_or_else(|| "OpenCode config must contain a provider object".to_string())
}

fn convert_key(key: &str) -> Result<String, String> {
    if let Some(name) = key.strip_prefix("env:") {
        if name.trim().is_empty() {
            return Err("key reference name must not be empty".to_string());
        }

        return Ok(format!("{{env:{name}}}"));
    }

    if let Some(name) = key.strip_prefix("file:") {
        if name.trim().is_empty() {
            return Err("key reference name must not be empty".to_string());
        }

        return Ok(format!("{{file:~/.llmcfg/keys/{name}}}"));
    }

    Err("key must use env:NAME or file:NAME".to_string())
}

pub fn desired_provider(provider: &Provider) -> Result<serde_json::Value, String> {
    // 把 manifest 中的一个 Provider 转成 OpenCode 的 provider JSON
    // 返回一个 serde_json::Value
    let api = provider.api.ok_or_else(|| {
        "provider has no API because it uses a target-specific preset".to_string()
    })?;
    let npm = match api {
        ApiKind::OpenaiCompletions => "@ai-sdk/openai-compatible",
        ApiKind::AnthropicMessages => "@ai-sdk/anthropic",
        ApiKind::OpenaiResponses => {
            return Err("unsupported API: openai-responses".to_string());
        }
    };

    let api_key = convert_key(provider.key_for_target("opencode"))?;

    let base_url = provider
        .base_url_for_target("opencode")
        .ok_or_else(|| "provider is missing baseURL".to_string())?;

    let mut models = serde_json::Map::new();

    for model in &provider.models {
        models.insert(
            model.id.clone(),
            json!({
                "name": model.name,
            }),
        );
    }

    Ok(json!({
        "npm": npm,
        "options": {
            "baseURL": base_url,
            "apiKey": api_key,
        },
        "models": models,
    }))
}

pub fn desired_providers(
    manifest: &crate::config::Manifest,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let mut providers = serde_json::Map::new();

    for (id, provider) in &manifest.providers {
        if !provider.targets.iter().any(|target| target == "opencode") {
            continue;
        }

        let desired = desired_provider(provider)?;
        providers.insert(id.clone(), desired);
    }

    Ok(providers)
}

pub fn render_manifest(
    config: &serde_json::Value,
    manifest: &crate::config::Manifest,
) -> Result<serde_json::Value, String> {
    let updates = desired_providers(manifest)?;
    let mut rendered = config.clone();
    let providers = rendered
        .get_mut("provider")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| "OpenCode config must contain a provider object".to_string())?;
    for (id, desired) in updates {
        let merged = providers
            .get(&id)
            .map(|existing| merge_managed_provider(existing, &desired))
            .unwrap_or(desired);
        providers.insert(id, merged);
    }
    Ok(rendered)
}

pub fn provider_matches_desired(actual: &serde_json::Value, desired: &serde_json::Value) -> bool {
    let Some(actual) = actual.as_object() else {
        return false;
    };
    let Some(desired) = desired.as_object() else {
        return false;
    };
    if actual.get("npm") != desired.get("npm") || actual.get("models") != desired.get("models") {
        return false;
    }
    let Some(actual_options) = actual.get("options").and_then(serde_json::Value::as_object) else {
        return false;
    };
    let Some(desired_options) = desired
        .get("options")
        .and_then(serde_json::Value::as_object)
    else {
        return false;
    };
    actual_options.get("baseURL") == desired_options.get("baseURL")
        && actual_options.get("apiKey") == desired_options.get("apiKey")
}

fn merge_managed_provider(
    existing: &serde_json::Value,
    desired: &serde_json::Value,
) -> serde_json::Value {
    let Some(desired_object) = desired.as_object() else {
        return desired.clone();
    };
    let mut merged = existing.as_object().cloned().unwrap_or_default();
    if let Some(npm) = desired_object.get("npm") {
        merged.insert("npm".to_string(), npm.clone());
    }
    if let Some(models) = desired_object.get("models") {
        merged.insert("models".to_string(), models.clone());
    }
    if let Some(desired_options) = desired_object
        .get("options")
        .and_then(serde_json::Value::as_object)
    {
        let mut options = merged
            .get("options")
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        for key in ["baseURL", "apiKey"] {
            if let Some(value) = desired_options.get(key) {
                options.insert(key.to_string(), value.clone());
            }
        }
        merged.insert("options".to_string(), serde_json::Value::Object(options));
    }
    serde_json::Value::Object(merged)
}

pub fn render_manifest_to_path(
    source_path: &std::path::Path,
    output_path: &std::path::Path,
    manifest: &crate::config::Manifest,
) -> Result<(), String> {
    let config = read_config(source_path)?;
    let rendered = render_manifest(&config, manifest)?;
    write_config(output_path, &rendered)
}

pub fn backup_config(
    source_path: &std::path::Path,
    backup_path: &std::path::Path,
) -> Result<(), String> {
    let mut source = std::fs::File::open(source_path).map_err(|error| error.to_string())?;
    let mut backup = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(backup_path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "backup path already exists".to_string()
            } else {
                error.to_string()
            }
        })?;

    match std::io::copy(&mut source, &mut backup) {
        Ok(_) => match backup.sync_all() {
            Ok(()) => Ok(()),
            Err(error) => {
                drop(backup);
                let _ = std::fs::remove_file(backup_path);
                Err(error.to_string())
            }
        },
        Err(error) => {
            drop(backup);
            let _ = std::fs::remove_file(backup_path);
            Err(error.to_string())
        }
    }
}

/// Save the current target configuration as the single managed rollback copy.
/// The existing rollback copy is replaced atomically so repeated applies do not
/// create an unbounded collection of backup files.
pub fn backup_config_latest(
    source_path: &std::path::Path,
    backup_path: &std::path::Path,
) -> Result<(), String> {
    let contents = std::fs::read(source_path).map_err(|error| error.to_string())?;
    let temporary_path = unique_sibling_path(backup_path, "backup")?;
    let write_result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)
            .map_err(|error| error.to_string())?;
        use std::io::Write;
        file.write_all(&contents)
            .map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary_path);
        return Err(error);
    }

    let replace_result = if backup_path.exists() {
        replace_file_atomically(backup_path, &contents)
    } else {
        std::fs::rename(&temporary_path, backup_path).map_err(|error| error.to_string())
    };
    let _ = std::fs::remove_file(&temporary_path);
    replace_result
}

pub fn managed_backup_path(source_path: &std::path::Path) -> std::path::PathBuf {
    std::path::PathBuf::from(format!(
        "{}.llm-config-rs.bak",
        source_path.to_string_lossy()
    ))
}

pub fn prepared_path_for_apply(
    source_path: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    unique_sibling_path(source_path, "prepared")
}

fn unique_sibling_path(path: &std::path::Path, role: &str) -> Result<std::path::PathBuf, String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| "apply path must refer to a file".to_string())?
        .to_string_lossy();
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    for attempt in 0..100 {
        let candidate = parent.join(format!(
            ".{name}.llm-config-rs-{role}-{}-{timestamp}-{attempt}.tmp",
            std::process::id()
        ));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(format!("could not allocate a temporary {role} path"))
}

pub fn write_bytes_new(path: &std::path::Path, contents: &[u8]) -> Result<(), String> {
    use std::io::Write;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "prepared path already exists".to_string()
            } else {
                error.to_string()
            }
        })?;

    match file.write_all(contents) {
        Ok(()) => match file.sync_all() {
            Ok(()) => Ok(()),
            Err(error) => {
                drop(file);
                let _ = std::fs::remove_file(path);
                Err(error.to_string())
            }
        },
        Err(error) => {
            drop(file);
            let _ = std::fs::remove_file(path);
            Err(error.to_string())
        }
    }
}

fn write_config_new(path: &std::path::Path, config: &serde_json::Value) -> Result<(), String> {
    let contents = serde_json::to_vec_pretty(config).map_err(|error| error.to_string())?;
    write_bytes_new(path, &contents)
}

fn resolve_path_for_comparison(path: &std::path::Path) -> Result<std::path::PathBuf, String> {
    if path.exists() {
        return std::fs::canonicalize(path).map_err(|error| error.to_string());
    }

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(path)
    };
    let parent = absolute
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let file_name = absolute
        .file_name()
        .ok_or_else(|| "apply paths must refer to files".to_string())?;

    match std::fs::canonicalize(parent) {
        Ok(resolved_parent) => Ok(resolved_parent.join(file_name)),
        Err(_) => {
            let mut normalized = std::path::PathBuf::new();
            for component in absolute.components() {
                match component {
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir => {
                        normalized.pop();
                    }
                    other => normalized.push(other.as_os_str()),
                }
            }
            Ok(normalized)
        }
    }
}

pub fn ensure_distinct_apply_paths(
    source_path: &std::path::Path,
    backup_path: &std::path::Path,
    prepared_path: &std::path::Path,
) -> Result<(), String> {
    let paths = [source_path, backup_path, prepared_path];
    let mut resolved = Vec::with_capacity(paths.len());

    for path in paths {
        let candidate = resolve_path_for_comparison(path)?;
        if resolved.contains(&candidate) {
            return Err("source, backup, and prepared paths must be different".to_string());
        }
        resolved.push(candidate);
    }

    Ok(())
}

pub fn prepare_manifest_apply(
    source_path: &std::path::Path,
    backup_path: &std::path::Path,
    output_path: &std::path::Path,
    manifest: &crate::config::Manifest,
) -> Result<(), String> {
    ensure_distinct_apply_paths(source_path, backup_path, output_path)?;

    if output_path.exists() {
        return Err("prepared path already exists".to_string());
    }

    backup_config_latest(source_path, backup_path)?;
    let source = read_config(source_path)?;
    let rendered = render_manifest(&source, manifest)?;
    write_config_new(output_path, &rendered)
}

pub fn commit_prepared_config(
    prepared_path: &std::path::Path,
    target_path: &std::path::Path,
) -> Result<(), String> {
    let prepared_contents = std::fs::read(prepared_path).map_err(|error| error.to_string())?;
    replace_file_atomically(target_path, &prepared_contents)
}

pub fn commit_prepared_config_with_rollback(
    prepared_path: &std::path::Path,
    backup_path: &std::path::Path,
    target_path: &std::path::Path,
) -> Result<(), String> {
    commit_prepared_file_with_rollback(prepared_path, backup_path, target_path)
}

pub fn commit_prepared_file_with_rollback(
    prepared_path: &std::path::Path,
    backup_path: &std::path::Path,
    target_path: &std::path::Path,
) -> Result<(), String> {
    match commit_prepared_config(prepared_path, target_path) {
        Ok(()) => Ok(()),
        Err(commit_error) => match restore_file(backup_path, target_path) {
            Ok(()) => Err(format!("commit failed: {commit_error}; backup restored")),
            Err(restore_error) => Err(format!(
                "commit failed: {commit_error}; rollback failed: {restore_error}"
            )),
        },
    }
}

pub fn verify_applied_config_with_rollback(
    config_path: &std::path::Path,
    backup_path: &std::path::Path,
    manifest: &crate::config::Manifest,
) -> Result<(), String> {
    match verify_applied_config(config_path, manifest) {
        Ok(()) => Ok(()),
        Err(verify_error) => match restore_backup(backup_path, config_path) {
            Ok(()) => Err(format!(
                "verification failed: {verify_error}; backup restored"
            )),
            Err(restore_error) => Err(format!(
                "verification failed: {verify_error}; rollback failed: {restore_error}"
            )),
        },
    }
}

fn validate_manifest_for_apply(manifest: &crate::config::Manifest) -> Result<(), String> {
    match manifest.validate() {
        Ok(()) => Ok(()),
        Err(errors) => {
            let details = errors
                .into_iter()
                .map(|error| format!("- {error}"))
                .collect::<Vec<_>>()
                .join("\n");

            Err(format!("manifest is invalid:\n{details}"))
        }
    }
}

pub fn ensure_source_unchanged(path: &std::path::Path, original: &[u8]) -> Result<(), String> {
    let current = std::fs::read(path).map_err(|error| error.to_string())?;

    if current != original {
        return Err("source config changed during apply".to_string());
    }

    Ok(())
}

fn manifest_requires_apply(
    source_path: &std::path::Path,
    manifest: &crate::config::Manifest,
) -> Result<bool, String> {
    let current = read_providers(source_path)?;
    let desired = desired_providers(manifest)?;

    Ok(desired.iter().any(|(id, expected)| {
        current
            .get(id)
            .is_none_or(|actual| !provider_matches_desired(actual, expected))
    }))
}

pub fn ensure_target_writable(path: &std::path::Path) -> Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("failed to read target metadata: {error}"))?;

    if metadata.permissions().readonly() {
        return Err("target config is read-only".to_string());
    }

    Ok(())
}

pub fn apply_manifest(
    source_path: &std::path::Path,
    backup_path: &std::path::Path,
    prepared_path: &std::path::Path,
    manifest: &crate::config::Manifest,
) -> Result<(), String> {
    validate_manifest_for_apply(manifest)?;

    if !manifest_requires_apply(source_path, manifest)? {
        return Ok(());
    }

    ensure_target_writable(source_path)?;

    let original = std::fs::read(source_path)
        .map_err(|error| format!("failed to read source config: {error}"))?;

    prepare_manifest_apply(source_path, backup_path, prepared_path, manifest)?;

    ensure_source_unchanged(source_path, &original)?;

    commit_prepared_config_with_rollback(prepared_path, backup_path, source_path)?;

    verify_applied_config_with_rollback(source_path, backup_path, manifest)
}

pub fn verify_applied_config(
    config_path: &std::path::Path,
    manifest: &crate::config::Manifest,
) -> Result<(), String> {
    let config = read_config(config_path)?;
    let current = config
        .get("provider")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "OpenCode config must contain a provider object".to_string())?;

    let desired = desired_providers(manifest)?;

    for (id, expected) in desired {
        match current.get(&id) {
            None => {
                return Err(format!("applied config missing provider '{id}'"));
            }
            Some(actual) if !provider_matches_desired(actual, &expected) => {
                return Err(format!(
                    "applied config provider '{id}' does not match desired configuration"
                ));
            }
            Some(_) => {}
        }
    }

    Ok(())
}

pub fn restore_backup(
    backup_path: &std::path::Path,
    target_path: &std::path::Path,
) -> Result<(), String> {
    let backup_contents =
        std::fs::read(backup_path).map_err(|error| format!("backup config is invalid: {error}"))?;
    parse_config(&backup_contents).map_err(|error| format!("backup config is invalid: {error}"))?;
    restore_contents(backup_path, target_path, &backup_contents)
}

pub fn restore_file(
    backup_path: &std::path::Path,
    target_path: &std::path::Path,
) -> Result<(), String> {
    let backup_contents = std::fs::read(backup_path).map_err(|error| error.to_string())?;
    restore_contents(backup_path, target_path, &backup_contents)
}

fn restore_contents(
    backup_path: &std::path::Path,
    target_path: &std::path::Path,
    backup_contents: &[u8],
) -> Result<(), String> {
    ensure_target_writable(target_path)?;

    let resolved_backup = std::fs::canonicalize(backup_path)
        .map_err(|error| format!("failed to resolve backup path: {error}"))?;
    let resolved_target = std::fs::canonicalize(target_path)
        .map_err(|error| format!("failed to resolve target path: {error}"))?;

    if resolved_backup == resolved_target {
        return Err("backup and target paths must be different".to_string());
    }

    replace_file_atomically(target_path, backup_contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_provider() -> Provider {
        serde_yaml::from_str(
            r#"
key: file:TEST_API_KEY
targets:
  - opencode
api: openai-completions
baseURL: https://api.example.com/v1
models:
  - id: test-model
    name: Test Model
"#,
        )
        .expect("test provider should parse")
    }

    #[test]
    fn test_read_providers_succeeds() {
        let path = std::path::Path::new("tests/fixtures/test.json");
        let providers = read_providers(path).expect("valid fixture should parse");

        assert!(providers.contains_key("example-provider"));
    }

    #[test]
    fn read_config_returns_complete_config() {
        let path = std::path::Path::new("tests/fixtures/test.json");
        let config = read_config(path).expect("valid config should parse");

        assert_eq!(config["theme"], "dark");
        assert!(config["provider"]["example-provider"].is_object());
    }

    #[test]
    fn test_read_providers_missing_file() {
        let path = std::path::Path::new("tests/fixtures/missing.json");

        assert!(read_providers(path).is_err());
    }

    #[test]
    fn test_read_providers_invalid_json() {
        let path = std::path::Path::new("tests/fixtures/invalid.json");

        assert!(read_providers(path).is_err());
    }

    #[test]
    fn read_config_rejects_non_object_json() {
        let path = std::path::Path::new("tests/fixtures/array.json");
        let error = read_config(path).expect_err("array config should be rejected");

        assert_eq!(error, "OpenCode config must be an object");
    }

    #[test]
    fn test_read_providers_missing_provider() {
        let path = std::path::Path::new("tests/fixtures/missing_provider.json");
        let result = read_providers(path);
        assert_eq!(
            result.expect_err("missing provider should be rejected"),
            "OpenCode config must contain a provider object"
        );
    }

    #[test]
    fn desired_provider_converts_openai_provider() {
        let provider = test_provider();

        let result = desired_provider(&provider).expect("provider conversion should succeed");

        assert_eq!(result["npm"], "@ai-sdk/openai-compatible");

        assert_eq!(result["options"]["baseURL"], "https://api.example.com/v1");

        assert_eq!(
            result["options"]["apiKey"],
            "{file:~/.llmcfg/keys/TEST_API_KEY}"
        );

        assert_eq!(result["models"]["test-model"]["name"], "Test Model");
    }

    #[test]
    fn desired_provider_converts_env_key() {
        let mut provider = test_provider();
        provider.key = "env:OPENAI_API_KEY".to_string();

        let result = desired_provider(&provider).expect("provider conversion should succeed");

        assert_eq!(result["options"]["apiKey"], "{env:OPENAI_API_KEY}");
    }

    #[test]
    fn desired_provider_maps_anthropic_api() {
        let mut provider = test_provider();
        provider.api = Some(ApiKind::AnthropicMessages);

        let result = desired_provider(&provider).expect("provider conversion should succeed");

        assert_eq!(result["npm"], "@ai-sdk/anthropic");
    }

    #[test]
    fn desired_provider_prefers_opencode_base_url() {
        let mut provider = test_provider();
        provider.base_url_by_target.insert(
            "opencode".to_string(),
            "https://opencode.example.com/v1".to_string(),
        );

        let result = desired_provider(&provider).expect("provider conversion should succeed");

        assert_eq!(
            result["options"]["baseURL"],
            "https://opencode.example.com/v1"
        );
    }

    #[test]
    fn desired_provider_rejects_unsupported_api() {
        let mut provider = test_provider();
        provider.api = Some(ApiKind::OpenaiResponses);

        let error = desired_provider(&provider).expect_err("unsupported API should fail");

        assert!(error.contains("unsupported API"));
    }

    #[test]
    fn desired_provider_rejects_invalid_key() {
        let mut provider = test_provider();
        provider.key = "literal-secret".to_string();

        let error = desired_provider(&provider).expect_err("literal key should fail");

        assert_eq!(error, "key must use env:NAME or file:NAME");
    }

    #[test]
    fn desired_provider_rejects_empty_key_reference() {
        let mut provider = test_provider();
        provider.key = "env:".to_string();

        let error = desired_provider(&provider).expect_err("empty key reference should fail");

        assert_eq!(error, "key reference name must not be empty");
    }

    #[test]
    fn desired_providers_converts_opencode_provider() {
        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let updates = desired_providers(&manifest).expect("provider conversion should succeed");

        assert_eq!(updates.len(), 1);
        assert_eq!(
            updates["test-provider"]["options"]["baseURL"],
            "https://api.example.com/v1"
        );
        assert_eq!(
            updates["test-provider"]["options"]["apiKey"],
            "{file:~/.llmcfg/keys/TEST_API_KEY}"
        );
    }

    #[test]
    fn desired_providers_ignores_non_opencode_provider() {
        let mut provider = test_provider();
        provider.targets = vec!["dsh".to_string()];
        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("dsh-provider".to_string(), provider);

        let updates = desired_providers(&manifest).expect("provider conversion should succeed");

        assert!(updates.is_empty());
    }

    #[test]
    fn desired_providers_returns_conversion_error() {
        let mut provider = test_provider();
        provider.key = "literal-secret".to_string();
        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), provider);

        let error = desired_providers(&manifest).expect_err("invalid key should fail");

        assert_eq!(error, "key must use env:NAME or file:NAME");
    }

    #[test]
    fn render_config_adds_provider_and_preserves_existing_data() {
        let path = std::path::Path::new("tests/fixtures/test.json");
        let config = read_config(path).expect("valid config should parse");
        let desired =
            desired_provider(&test_provider()).expect("provider conversion should succeed");
        let mut updates = serde_json::Map::new();
        updates.insert("test-provider".to_string(), desired);

        let rendered = render_config(&config, &updates).expect("render should succeed");

        assert_eq!(rendered["theme"], "dark");
        assert!(rendered["provider"]["example-provider"].is_object());
        assert!(rendered["provider"]["test-provider"].is_object());
        assert!(config["provider"]["test-provider"].is_null());
    }

    #[test]
    fn render_config_replaces_existing_provider() {
        let path = std::path::Path::new("tests/fixtures/test.json");
        let config = read_config(path).expect("valid config should parse");
        let mut updates = serde_json::Map::new();
        updates.insert(
            "example-provider".to_string(),
            json!({"name": "Updated Example"}),
        );

        let rendered = render_config(&config, &updates).expect("render should succeed");

        assert_eq!(
            rendered["provider"]["example-provider"]["name"],
            "Updated Example"
        );
        assert_eq!(config["provider"]["example-provider"]["name"], "Example");
    }

    #[test]
    fn render_config_rejects_missing_provider_object() {
        let config = json!({"theme": "dark"});
        let mut updates = serde_json::Map::new();
        updates.insert("test-provider".to_string(), json!({"name": "Test"}));

        let error = render_config(&config, &updates).expect_err("missing provider should fail");

        assert_eq!(error, "OpenCode config must contain a provider object");
    }

    #[test]
    fn write_config_writes_and_overwrites_json() {
        let path = std::env::temp_dir().join(format!(
            "llm-config-rs-write-test-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock should be after Unix epoch")
                .as_nanos()
        ));
        let first_config = json!({"theme": "light"});
        let second_config = json!({
            "provider": {
                "test-provider": {
                    "name": "Test"
                }
            },
            "theme": "dark"
        });

        write_config(&path, &first_config).expect("first config should be written");
        write_config(&path, &second_config).expect("second config should overwrite the first");
        let loaded = read_config(&path).expect("written config should be readable");

        assert_eq!(loaded, second_config);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn write_config_returns_error_for_missing_parent_directory() {
        let path = std::env::temp_dir()
            .join(format!(
                "llm-config-rs-missing-directory-{}",
                std::process::id()
            ))
            .join("config.json");

        let error = write_config(&path, &json!({})).expect_err("missing directory should fail");

        assert!(!error.is_empty());
    }

    #[test]
    fn write_config_new_refuses_to_overwrite_existing_file() {
        let path = std::env::temp_dir().join(format!(
            "llm-config-rs-create-new-write-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock should be after Unix epoch")
                .as_nanos()
        ));
        let existing = json!({"theme": "preserve"});
        let replacement = json!({"theme": "replace"});

        write_config(&path, &existing).expect("existing file should be written");
        let original = std::fs::read(&path).expect("existing file should be readable");

        let error = write_config_new(&path, &replacement)
            .expect_err("exclusive create should refuse an existing file");

        assert_eq!(error, "prepared path already exists");
        assert_eq!(
            std::fs::read(&path).expect("existing file should remain readable"),
            original
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn replace_file_atomically_cleans_temporary_file_when_replacement_fails() {
        let temp_dir = std::env::temp_dir();
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock should be after Unix epoch")
                .as_nanos()
        );
        let target_path =
            temp_dir.join(format!("llm-config-rs-atomic-failure-target-{suffix}.json"));
        let original = br#"{"theme":"original"}"#;
        let replacement = br#"{"theme":"replacement"}"#;

        std::fs::write(&target_path, original).expect("target should be written");

        let temporary_path = std::cell::RefCell::new(None);
        let error = replace_file_atomically_with(&target_path, replacement, |source, _target| {
            *temporary_path.borrow_mut() = Some(source.to_path_buf());
            Err("simulated replacement failure".to_string())
        })
        .expect_err("replacement failure should be returned");

        assert_eq!(error, "simulated replacement failure");
        assert_eq!(
            std::fs::read(&target_path).expect("target should remain readable"),
            original
        );

        let temporary_path = temporary_path
            .into_inner()
            .expect("replacement function should receive the temporary path");
        assert!(!temporary_path.exists());

        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn render_manifest_builds_complete_config() {
        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let path = std::path::Path::new("tests/fixtures/test.json");
        let config = read_config(path).expect("valid config should parse");

        let rendered =
            render_manifest(&config, &manifest).expect("manifest should render successfully");

        assert_eq!(rendered["theme"], "dark");
        assert!(rendered["provider"]["example-provider"].is_object());
        assert!(rendered["provider"]["test-provider"].is_object());
        assert_eq!(
            rendered["provider"]["test-provider"]["options"]["baseURL"],
            "https://api.example.com/v1"
        );

        assert!(config["provider"]["test-provider"].is_null());
    }

    #[test]
    fn render_manifest_to_path_writes_complete_config() {
        let source_path = std::path::Path::new("tests/fixtures/test.json");
        let output_path = std::env::temp_dir().join(format!(
            "llm-config-rs-render-test-{}.json",
            std::process::id()
        ));

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        render_manifest_to_path(source_path, &output_path, &manifest)
            .expect("rendered config should be written");

        let rendered = read_config(&output_path).expect("output config should be readable");
        let original = read_config(source_path).expect("source config should be readable");

        assert_eq!(rendered["theme"], "dark");
        assert!(rendered["provider"]["example-provider"].is_object());
        assert!(rendered["provider"]["test-provider"].is_object());

        // 源配置仍然保持不变
        assert!(original["provider"]["test-provider"].is_null());

        let _ = std::fs::remove_file(&output_path);
    }

    #[test]
    fn backup_config_copies_source_file() {
        let source_path = std::path::Path::new("tests/fixtures/test.json");
        let backup_path = std::env::temp_dir().join(format!(
            "llm-config-rs-backup-test-{}.json",
            std::process::id()
        ));

        backup_config(source_path, &backup_path).expect("backup should be created");

        let source = std::fs::read_to_string(source_path).expect("source should be readable");
        let backup = std::fs::read_to_string(&backup_path).expect("backup should be readable");

        assert_eq!(backup, source);

        let _ = std::fs::remove_file(&backup_path);
    }

    #[test]
    fn backup_config_returns_error_for_missing_source() {
        let source_path = std::path::Path::new("tests/fixtures/missing.json");
        let backup_path = std::env::temp_dir().join(format!(
            "llm-config-rs-missing-backup-{}.json",
            std::process::id()
        ));

        let error =
            backup_config(source_path, &backup_path).expect_err("missing source should fail");

        assert!(!error.is_empty());

        let _ = std::fs::remove_file(&backup_path);
    }

    #[test]
    fn prepare_manifest_apply_creates_backup_and_output() {
        let source_path = std::path::Path::new("tests/fixtures/test.json");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let backup_path = temp_dir.join(format!("llm-config-rs-prepare-backup-{suffix}.json"));
        let output_path = temp_dir.join(format!("llm-config-rs-prepare-output-{suffix}.json"));

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        prepare_manifest_apply(source_path, &backup_path, &output_path, &manifest)
            .expect("apply preparation should succeed");

        let source = read_config(source_path).expect("source should be readable");
        let backup = read_config(&backup_path).expect("backup should be readable");
        let output = read_config(&output_path).expect("output should be readable");

        assert_eq!(backup, source);
        assert_eq!(output["theme"], "dark");
        assert!(output["provider"]["example-provider"].is_object());
        assert!(output["provider"]["test-provider"].is_object());

        // 源配置仍然没有被修改
        assert!(source["provider"]["test-provider"].is_null());

        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&output_path);
    }

    #[test]
    fn ensure_distinct_apply_paths_rejects_all_collisions_and_path_aliases() {
        let source_path = std::path::Path::new("tests/fixtures/test.json");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();
        let first_output = temp_dir.join(format!("llm-config-rs-path-check-a-{suffix}.json"));
        let second_output = temp_dir.join(format!("llm-config-rs-path-check-b-{suffix}.json"));
        let shared_output = temp_dir.join(format!("llm-config-rs-path-check-shared-{suffix}.json"));
        let aliased_output = temp_dir
            .join(format!("llm-config-rs-path-check-missing-{suffix}"))
            .join("..")
            .join(format!("llm-config-rs-path-check-shared-{suffix}.json"));

        let collisions = [
            (source_path, source_path, first_output.as_path()),
            (source_path, second_output.as_path(), source_path),
            (
                source_path,
                shared_output.as_path(),
                shared_output.as_path(),
            ),
            (
                source_path,
                aliased_output.as_path(),
                shared_output.as_path(),
            ),
        ];

        for (source, backup, prepared) in collisions {
            let error = ensure_distinct_apply_paths(source, backup, prepared)
                .expect_err("colliding paths should be rejected");

            assert_eq!(
                error,
                "source, backup, and prepared paths must be different"
            );
        }
    }

    #[test]
    fn prepare_manifest_apply_rejects_colliding_paths_before_creating_backup() {
        let fixture_path = std::path::Path::new("tests/fixtures/test.json");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();
        let source_path = temp_dir.join(format!(
            "llm-config-rs-colliding-prepare-source-{suffix}.json"
        ));
        let shared_path = temp_dir.join(format!(
            "llm-config-rs-colliding-prepare-output-{suffix}.json"
        ));

        std::fs::copy(fixture_path, &source_path).expect("temporary source should be created");
        let original = std::fs::read(&source_path).expect("source should be readable");

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let error = prepare_manifest_apply(&source_path, &shared_path, &shared_path, &manifest)
            .expect_err("colliding paths should be rejected");

        assert_eq!(
            error,
            "source, backup, and prepared paths must be different"
        );
        assert!(!shared_path.exists());
        assert_eq!(
            std::fs::read(&source_path).expect("source should remain readable"),
            original
        );

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&shared_path);
    }

    #[test]
    fn commit_prepared_config_replaces_target_file() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let prepared_path = temp_dir.join(format!("llm-config-rs-prepared-{suffix}.json"));
        let target_path = temp_dir.join(format!("llm-config-rs-target-{suffix}.json"));

        let prepared = json!({
            "provider": {
                "test-provider": {
                    "name": "Prepared"
                }
            },
            "theme": "dark"
        });

        let target = json!({
            "provider": {
                "old-provider": {
                    "name": "Old"
                }
            },
            "theme": "light"
        });

        write_config(&prepared_path, &prepared).expect("prepared config should be written");
        write_config(&target_path, &target).expect("target config should be written");

        commit_prepared_config(&prepared_path, &target_path)
            .expect("prepared config should be committed");

        let committed = read_config(&target_path).expect("target config should be readable");

        assert_eq!(committed, prepared);

        let _ = std::fs::remove_file(&prepared_path);
        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn commit_prepared_config_returns_error_for_missing_prepared_file() {
        let prepared_path = std::path::Path::new("tests/fixtures/missing.json");
        let target_path = std::env::temp_dir().join(format!(
            "llm-config-rs-missing-prepared-target-{}.json",
            std::process::id()
        ));

        let error = commit_prepared_config(prepared_path, &target_path)
            .expect_err("missing prepared file should fail");

        assert!(!error.is_empty());
        assert!(!target_path.exists());

        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn apply_manifest_updates_source_and_keeps_backup() {
        let fixture_path = std::path::Path::new("tests/fixtures/test.json");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let source_path = temp_dir.join(format!("llm-config-rs-apply-source-{suffix}.json"));
        let backup_path = temp_dir.join(format!("llm-config-rs-apply-backup-{suffix}.json"));
        let prepared_path = temp_dir.join(format!("llm-config-rs-apply-prepared-{suffix}.json"));

        std::fs::copy(fixture_path, &source_path).expect("temporary source should be created");

        let original = read_config(&source_path).expect("source should be readable before apply");

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        apply_manifest(&source_path, &backup_path, &prepared_path, &manifest)
            .expect("manifest should be applied");

        let updated = read_config(&source_path).expect("source should be readable after apply");
        let backup = read_config(&backup_path).expect("backup should be readable");

        assert_eq!(backup, original);
        assert_eq!(updated["theme"], "dark");
        assert!(updated["provider"]["example-provider"].is_object());
        assert!(updated["provider"]["test-provider"].is_object());
        assert_eq!(
            updated["provider"]["test-provider"]["options"]["baseURL"],
            "https://api.example.com/v1"
        );

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&prepared_path);
    }

    #[test]
    fn apply_manifest_returns_error_when_prepared_output_cannot_be_written() {
        let fixture_path = std::path::Path::new("tests/fixtures/test.json");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let source_path =
            temp_dir.join(format!("llm-config-rs-apply-failure-source-{suffix}.json"));
        let backup_path =
            temp_dir.join(format!("llm-config-rs-apply-failure-backup-{suffix}.json"));
        let prepared_path = temp_dir
            .join(format!("llm-config-rs-apply-missing-directory-{suffix}"))
            .join("prepared.json");

        std::fs::copy(fixture_path, &source_path).expect("temporary source should be created");

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let error = apply_manifest(&source_path, &backup_path, &prepared_path, &manifest)
            .expect_err("missing prepared directory should fail");

        assert!(!error.is_empty());
        assert!(backup_path.exists());
        assert!(!prepared_path.exists());

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&backup_path);
    }

    #[test]
    fn restore_backup_replaces_target_with_backup() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let backup_path = temp_dir.join(format!("llm-config-rs-restore-backup-{suffix}.json"));
        let target_path = temp_dir.join(format!("llm-config-rs-restore-target-{suffix}.json"));

        let backup = json!({
            "provider": {
                "original-provider": {
                    "name": "Original"
                }
            },
            "theme": "dark"
        });

        let changed = json!({
            "provider": {
                "changed-provider": {
                    "name": "Changed"
                }
            },
            "theme": "light"
        });

        write_config(&backup_path, &backup).expect("backup should be written");
        write_config(&target_path, &changed).expect("target should be written");
        let backup_bytes = std::fs::read(&backup_path).expect("backup should be readable");

        restore_backup(&backup_path, &target_path).expect("backup should be restored");

        let restored = read_config(&target_path).expect("restored target should be readable");

        assert_eq!(restored, backup);
        assert_eq!(
            std::fs::read(&target_path).expect("restored bytes should be readable"),
            backup_bytes
        );

        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn restore_backup_returns_error_for_missing_backup() {
        let backup_path = std::path::Path::new("tests/fixtures/missing.json");
        let target_path = std::env::temp_dir().join(format!(
            "llm-config-rs-missing-restore-target-{}.json",
            std::process::id()
        ));

        let error =
            restore_backup(backup_path, &target_path).expect_err("missing backup should fail");

        assert!(!error.is_empty());
        assert!(!target_path.exists());

        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn restore_backup_rejects_invalid_json_without_changing_target() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let backup_path = temp_dir.join(format!(
            "llm-config-rs-invalid-restore-backup-{suffix}.json"
        ));
        let target_path = temp_dir.join(format!(
            "llm-config-rs-invalid-restore-target-{suffix}.json"
        ));
        let invalid_backups = [b"{invalid json}".as_slice(), b"[]".as_slice()];
        let target = json!({
            "provider": {
                "unchanged-provider": {
                    "name": "Unchanged"
                }
            }
        });

        write_config(&target_path, &target).expect("target should be written");
        let original_target = std::fs::read(&target_path).expect("target should be readable");

        for invalid_backup in invalid_backups {
            std::fs::write(&backup_path, invalid_backup).expect("invalid backup should be written");
            let original_backup = std::fs::read(&backup_path).expect("backup should be readable");

            let error = restore_backup(&backup_path, &target_path)
                .expect_err("invalid backup should be rejected");

            assert!(error.contains("backup config is invalid"));
            assert_eq!(
                std::fs::read(&backup_path).expect("backup should remain readable"),
                original_backup
            );
            assert_eq!(
                std::fs::read(&target_path).expect("target should remain readable"),
                original_target
            );
        }

        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn restore_backup_rejects_readonly_target_without_changing_files() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let backup_path = temp_dir.join(format!(
            "llm-config-rs-readonly-restore-backup-{suffix}.json"
        ));
        let target_path = temp_dir.join(format!(
            "llm-config-rs-readonly-restore-target-{suffix}.json"
        ));

        let backup = json!({
            "provider": {
                "original-provider": {
                    "name": "Original"
                }
            }
        });
        let changed = json!({
            "provider": {
                "changed-provider": {
                    "name": "Changed"
                }
            }
        });

        write_config(&backup_path, &backup).expect("backup should be written");
        write_config(&target_path, &changed).expect("target should be written");

        let original_backup = std::fs::read(&backup_path).expect("backup should be readable");
        let original_target = std::fs::read(&target_path).expect("target should be readable");

        let mut permissions = std::fs::metadata(&target_path)
            .expect("target metadata should be readable")
            .permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&target_path, permissions).expect("target should become readonly");

        let error = restore_backup(&backup_path, &target_path)
            .expect_err("readonly target should reject restore");

        assert_eq!(error, "target config is read-only");
        assert_eq!(
            std::fs::read(&backup_path).expect("backup should remain readable"),
            original_backup
        );
        assert_eq!(
            std::fs::read(&target_path).expect("target should remain readable"),
            original_target
        );

        let mut permissions = std::fs::metadata(&target_path)
            .expect("target metadata should be readable")
            .permissions();
        permissions.set_readonly(false);
        std::fs::set_permissions(&target_path, permissions)
            .expect("target should become writable again");

        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn commit_failure_restores_backup() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let backup_path = temp_dir.join(format!("llm-config-rs-rollback-backup-{suffix}.json"));
        let target_path = temp_dir.join(format!("llm-config-rs-rollback-target-{suffix}.json"));
        let prepared_path = temp_dir.join(format!("llm-config-rs-rollback-missing-{suffix}.json"));

        let original = json!({
            "provider": {
                "original-provider": {
                    "name": "Original"
                }
            },
            "theme": "dark"
        });

        let changed = json!({
            "provider": {
                "changed-provider": {
                    "name": "Changed"
                }
            },
            "theme": "light"
        });

        write_config(&backup_path, &original).expect("backup should be written");
        write_config(&target_path, &changed).expect("target should be written");

        let error =
            commit_prepared_config_with_rollback(&prepared_path, &backup_path, &target_path)
                .expect_err("missing prepared file should fail");

        assert!(error.contains("commit failed"));
        assert!(error.contains("backup restored"));

        let restored = read_config(&target_path).expect("restored target should be readable");

        assert_eq!(restored, original);

        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn successful_commit_does_not_change_backup() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let backup_path = temp_dir.join(format!("llm-config-rs-success-backup-{suffix}.json"));
        let prepared_path = temp_dir.join(format!("llm-config-rs-success-prepared-{suffix}.json"));
        let target_path = temp_dir.join(format!("llm-config-rs-success-target-{suffix}.json"));

        let backup = json!({
            "theme": "original"
        });

        let prepared = json!({
            "theme": "prepared"
        });

        let target = json!({
            "theme": "old"
        });

        write_config(&backup_path, &backup).expect("backup should be written");
        write_config(&prepared_path, &prepared).expect("prepared config should be written");
        write_config(&target_path, &target).expect("target should be written");

        commit_prepared_config_with_rollback(&prepared_path, &backup_path, &target_path)
            .expect("commit should succeed");

        assert_eq!(
            read_config(&target_path).expect("target should be readable"),
            prepared
        );
        assert_eq!(
            read_config(&backup_path).expect("backup should be readable"),
            backup
        );

        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&prepared_path);
        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn verify_applied_config_accepts_matching_config() {
        let source_path = std::path::Path::new("tests/fixtures/test.json");
        let output_path = std::env::temp_dir().join(format!(
            "llm-config-rs-verify-matching-{}.json",
            std::process::id()
        ));

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let source = read_config(source_path).expect("source should be readable");
        let rendered = render_manifest(&source, &manifest).expect("manifest should render");

        write_config(&output_path, &rendered).expect("rendered config should be written");

        verify_applied_config(&output_path, &manifest)
            .expect("matching config should pass verification");

        let _ = std::fs::remove_file(&output_path);
    }

    #[test]
    fn verify_applied_config_rejects_missing_provider() {
        let config_path = std::env::temp_dir().join(format!(
            "llm-config-rs-verify-missing-{}.json",
            std::process::id()
        ));

        let config = json!({
            "provider": {}
        });

        write_config(&config_path, &config).expect("config should be written");

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let error = verify_applied_config(&config_path, &manifest)
            .expect_err("missing provider should fail");

        assert_eq!(error, "applied config missing provider 'test-provider'");

        let _ = std::fs::remove_file(&config_path);
    }

    #[test]
    fn verify_applied_config_rejects_different_provider() {
        let config_path = std::env::temp_dir().join(format!(
            "llm-config-rs-verify-different-{}.json",
            std::process::id()
        ));

        let config = json!({
            "provider": {
                "test-provider": {
                    "npm": "different-provider"
                }
            }
        });

        write_config(&config_path, &config).expect("config should be written");

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let error = verify_applied_config(&config_path, &manifest)
            .expect_err("different provider should fail");

        assert_eq!(
            error,
            "applied config provider 'test-provider' does not match desired configuration"
        );

        let _ = std::fs::remove_file(&config_path);
    }

    #[test]
    fn verification_failure_restores_backup() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let backup_path = temp_dir.join(format!("llm-config-rs-verification-backup-{suffix}.json"));
        let target_path = temp_dir.join(format!("llm-config-rs-verification-target-{suffix}.json"));

        let original = json!({
            "provider": {
                "original-provider": {
                    "name": "Original"
                }
            },
            "theme": "dark"
        });

        let changed = json!({
            "provider": {
                "test-provider": {
                    "npm": "wrong-provider"
                }
            },
            "theme": "light"
        });

        write_config(&backup_path, &original).expect("backup should be written");
        write_config(&target_path, &changed).expect("target should be written");

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let error = verify_applied_config_with_rollback(&target_path, &backup_path, &manifest)
            .expect_err("verification should fail");

        assert!(error.contains("verification failed"));
        assert!(error.contains("backup restored"));

        let restored = read_config(&target_path).expect("restored target should be readable");

        assert_eq!(restored, original);

        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&target_path);
    }

    #[test]
    fn apply_manifest_rejects_invalid_manifest_before_backup() {
        let fixture_path = std::path::Path::new("tests/fixtures/test.json");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let source_path =
            temp_dir.join(format!("llm-config-rs-invalid-apply-source-{suffix}.json"));
        let backup_path =
            temp_dir.join(format!("llm-config-rs-invalid-apply-backup-{suffix}.json"));
        let prepared_path = temp_dir.join(format!(
            "llm-config-rs-invalid-apply-prepared-{suffix}.json"
        ));

        std::fs::copy(fixture_path, &source_path).expect("temporary source should be created");

        let original = read_config(&source_path).expect("source should be readable");

        let manifest = crate::config::Manifest::from_yaml(
            r#"
version: 1
providers:
  test-provider:
    key: literal-secret
    targets:
      - opencode
    api: openai-completions
    baseURL: https://api.example.com/v1
    models:
      - id: test-model
        name: Test Model
"#,
        )
        .expect("manifest should parse");

        let error = apply_manifest(&source_path, &backup_path, &prepared_path, &manifest)
            .expect_err("invalid manifest should fail");

        assert!(error.contains("manifest is invalid"));
        assert!(error.contains("key must use env:NAME or file:NAME"));
        assert!(!backup_path.exists());
        assert!(!prepared_path.exists());

        let current = read_config(&source_path).expect("source should remain readable");

        assert_eq!(current, original);

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&prepared_path);
    }

    #[test]
    fn backup_config_latest_replaces_existing_backup() {
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let source_path = temp_dir.join(format!(
            "llm-config-rs-existing-backup-source-{suffix}.json"
        ));
        let backup_path = temp_dir.join(format!(
            "llm-config-rs-existing-backup-target-{suffix}.json"
        ));

        let source = json!({
            "theme": "source"
        });

        let existing_backup = json!({
            "theme": "old-backup"
        });

        write_config(&source_path, &source).expect("source should be written");
        write_config(&backup_path, &existing_backup).expect("existing backup should be written");

        backup_config_latest(&source_path, &backup_path)
            .expect("existing backup should be replaced");

        let replaced = read_config(&backup_path).expect("replaced backup should remain readable");

        assert_ne!(replaced, existing_backup);
        assert_eq!(replaced, source);

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&backup_path);
    }

    #[test]
    fn prepare_manifest_apply_refuses_existing_prepared_file() {
        let fixture_path = std::path::Path::new("tests/fixtures/test.json");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let source_path = temp_dir.join(format!(
            "llm-config-rs-existing-prepared-source-{suffix}.json"
        ));
        let backup_path = temp_dir.join(format!(
            "llm-config-rs-existing-prepared-backup-{suffix}.json"
        ));
        let prepared_path = temp_dir.join(format!(
            "llm-config-rs-existing-prepared-output-{suffix}.json"
        ));

        std::fs::copy(fixture_path, &source_path).expect("temporary source should be created");

        let existing_prepared = json!({
            "theme": "old-prepared"
        });

        write_config(&prepared_path, &existing_prepared)
            .expect("existing prepared file should be written");

        let mut manifest = crate::config::Manifest::new();
        manifest.add_provider("test-provider".to_string(), test_provider());

        let error = prepare_manifest_apply(&source_path, &backup_path, &prepared_path, &manifest)
            .expect_err("existing prepared file should fail");

        assert_eq!(error, "prepared path already exists");
        assert!(!backup_path.exists());

        let preserved =
            read_config(&prepared_path).expect("existing prepared file should remain readable");

        assert_eq!(preserved, existing_prepared);

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&prepared_path);
    }

    #[test]
    fn ensure_source_unchanged_accepts_same_file() {
        let path = std::env::temp_dir().join(format!(
            "llm-config-rs-source-unchanged-{}.json",
            std::process::id()
        ));
        let content = br#"{"theme":"dark"}"#;

        std::fs::write(&path, content).expect("file should be written");

        ensure_source_unchanged(&path, content).expect("unchanged source should pass");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ensure_source_unchanged_rejects_changed_file() {
        let path = std::env::temp_dir().join(format!(
            "llm-config-rs-source-changed-{}.json",
            std::process::id()
        ));
        let original = br#"{"theme":"dark"}"#;
        let changed = br#"{"theme":"light"}"#;

        std::fs::write(&path, changed).expect("file should be written");

        let error =
            ensure_source_unchanged(&path, original).expect_err("changed source should fail");

        assert_eq!(error, "source config changed during apply");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ensure_source_unchanged_returns_error_for_missing_file() {
        let path = std::path::Path::new("tests/fixtures/missing.json");

        let error = ensure_source_unchanged(path, b"{}").expect_err("missing source should fail");

        assert!(!error.is_empty());
    }

    #[test]
    fn apply_manifest_skips_files_when_no_changes_are_needed() {
        let fixture_path = std::path::Path::new("tests/fixtures/opencode-matching.json");
        let manifest_path = std::path::Path::new("tests/fixtures/minimal.yaml");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let source_path = temp_dir.join(format!("llm-config-rs-noop-source-{suffix}.json"));
        let backup_path = temp_dir.join(format!("llm-config-rs-noop-backup-{suffix}.json"));
        let prepared_path = temp_dir.join(format!("llm-config-rs-noop-prepared-{suffix}.json"));

        std::fs::copy(fixture_path, &source_path).expect("temporary source should be created");

        let manifest = crate::config::Manifest::from_file(
            manifest_path
                .to_str()
                .expect("manifest path should be valid UTF-8"),
        )
        .expect("manifest should parse");

        let original = std::fs::read(&source_path).expect("source should be readable");

        apply_manifest(&source_path, &backup_path, &prepared_path, &manifest)
            .expect("unchanged config should succeed");

        let current = std::fs::read(&source_path).expect("source should remain readable");

        assert_eq!(current, original);
        assert!(!backup_path.exists());
        assert!(!prepared_path.exists());

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&prepared_path);
    }

    #[test]
    fn apply_manifest_rejects_readonly_target_before_creating_files() {
        let fixture_path = std::path::Path::new("tests/fixtures/test.json");
        let manifest_path = std::path::Path::new("tests/fixtures/minimal.yaml");
        let temp_dir = std::env::temp_dir();
        let suffix = std::process::id();

        let source_path =
            temp_dir.join(format!("llm-config-rs-readonly-apply-source-{suffix}.json"));
        let backup_path =
            temp_dir.join(format!("llm-config-rs-readonly-apply-backup-{suffix}.json"));
        let prepared_path = temp_dir.join(format!(
            "llm-config-rs-readonly-apply-prepared-{suffix}.json"
        ));

        std::fs::copy(fixture_path, &source_path).expect("temporary source should be created");

        let original = std::fs::read(&source_path).expect("source should be readable");
        let manifest = crate::config::Manifest::from_file(
            manifest_path
                .to_str()
                .expect("manifest path should be valid UTF-8"),
        )
        .expect("manifest should parse");

        let mut permissions = std::fs::metadata(&source_path)
            .expect("source metadata should be readable")
            .permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&source_path, permissions).expect("source should become readonly");

        let error = apply_manifest(&source_path, &backup_path, &prepared_path, &manifest)
            .expect_err("readonly target should be rejected");

        assert_eq!(error, "target config is read-only");
        assert_eq!(
            std::fs::read(&source_path).expect("source should remain readable"),
            original
        );
        assert!(!backup_path.exists());
        assert!(!prepared_path.exists());

        let mut permissions = std::fs::metadata(&source_path)
            .expect("source metadata should be readable")
            .permissions();
        permissions.set_readonly(false);
        std::fs::set_permissions(&source_path, permissions)
            .expect("source should become writable again");

        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&prepared_path);
    }

    #[test]
    fn ensure_target_writable_accepts_writable_file() {
        let path = std::env::temp_dir().join(format!(
            "llm-config-rs-writable-target-{}.json",
            std::process::id()
        ));

        std::fs::write(&path, b"{}").expect("file should be written");

        ensure_target_writable(&path).expect("writable file should pass");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ensure_target_writable_returns_error_for_missing_file() {
        let path = std::path::Path::new("tests/fixtures/missing.json");

        let error = ensure_target_writable(path).expect_err("missing file should fail");

        assert!(error.contains("failed to read target metadata"));
    }

    #[test]
    fn ensure_target_writable_rejects_readonly_file() {
        let path = std::env::temp_dir().join(format!(
            "llm-config-rs-readonly-target-{}.json",
            std::process::id()
        ));

        std::fs::write(&path, b"{}").expect("file should be written");

        let mut permissions = std::fs::metadata(&path)
            .expect("metadata should be readable")
            .permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).expect("file should become readonly");

        let error = ensure_target_writable(&path).expect_err("readonly file should fail");

        assert_eq!(error, "target config is read-only");

        let mut permissions = std::fs::metadata(&path)
            .expect("metadata should be readable")
            .permissions();
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).expect("file should become writable again");

        let _ = std::fs::remove_file(&path);
    }
}
