use crate::config::{Manifest, Provider};
use crate::plan::{ChangeKind, ProviderChange};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct ExternalAdapter {
    pub target: String,
    pub program: PathBuf,
}

#[derive(Debug, Clone)]
pub struct AdapterState {
    pub state: Value,
    pub current: BTreeMap<String, Value>,
}

#[derive(Debug, Serialize)]
struct Request<'a> {
    protocol: u32,
    operation: &'a str,
    target: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    config_path: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    existing: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    managed: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct Response {
    protocol: u32,
    ok: bool,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<String>,
}

impl ExternalAdapter {
    pub fn new(target: impl Into<String>, program: impl Into<PathBuf>) -> Result<Self, String> {
        let target = target.into();
        if !is_valid_target_id(&target) {
            return Err(format!(
                "custom target id must be a lowercase slug like 'myagent': {target}"
            ));
        }
        Ok(Self {
            target,
            program: program.into(),
        })
    }

    pub fn read(&self, config_path: &Path) -> Result<AdapterState, String> {
        let config_path = path_string(config_path)?;
        let result = self.invoke(Request {
            protocol: PROTOCOL_VERSION,
            operation: "read",
            target: &self.target,
            config_path: Some(&config_path),
            provider_id: None,
            provider: None,
            existing: None,
            state: None,
            managed: None,
        })?;
        let object = result
            .as_object()
            .ok_or_else(|| "custom adapter read result must be an object".to_string())?;
        let state = object
            .get("state")
            .cloned()
            .ok_or_else(|| "custom adapter read result is missing state".to_string())?;
        let current = object
            .get("current")
            .and_then(Value::as_object)
            .ok_or_else(|| "custom adapter read result is missing current object".to_string())?
            .iter()
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect();
        Ok(AdapterState { state, current })
    }

    pub fn desired(
        &self,
        provider_id: &str,
        provider: &Provider,
        existing: Option<&Value>,
    ) -> Result<Value, String> {
        let provider = serde_json::to_value(provider).map_err(|error| error.to_string())?;
        self.invoke(Request {
            protocol: PROTOCOL_VERSION,
            operation: "desired",
            target: &self.target,
            config_path: None,
            provider_id: Some(provider_id),
            provider: Some(provider),
            existing: Some(existing.cloned().unwrap_or(Value::Null)),
            state: None,
            managed: None,
        })
    }

    pub fn render(
        &self,
        state: &Value,
        managed: &BTreeMap<String, Value>,
    ) -> Result<String, String> {
        let result = self.invoke(Request {
            protocol: PROTOCOL_VERSION,
            operation: "render",
            target: &self.target,
            config_path: None,
            provider_id: None,
            provider: None,
            existing: None,
            state: Some(state.clone()),
            managed: Some(Value::Object(
                managed
                    .iter()
                    .map(|(id, value)| (id.clone(), value.clone()))
                    .collect(),
            )),
        })?;
        result
            .get("raw")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "custom adapter render result is missing raw text".to_string())
    }

    pub fn verify(
        &self,
        config_path: &Path,
        managed: &BTreeMap<String, Value>,
    ) -> Result<(), String> {
        let config_path = path_string(config_path)?;
        self.invoke(Request {
            protocol: PROTOCOL_VERSION,
            operation: "verify",
            target: &self.target,
            config_path: Some(&config_path),
            provider_id: None,
            provider: None,
            existing: None,
            state: None,
            managed: Some(Value::Object(
                managed
                    .iter()
                    .map(|(id, value)| (id.clone(), value.clone()))
                    .collect(),
            )),
        })?;
        Ok(())
    }

    pub fn build_plan(
        &self,
        manifest: &Manifest,
        state: &AdapterState,
    ) -> Result<(Vec<ProviderChange>, BTreeMap<String, Value>), String> {
        validate_manifest_for_target(manifest, &self.target)?;
        let mut changes = Vec::new();
        let mut managed = BTreeMap::new();
        for (id, provider) in &manifest.providers {
            if !provider.targets.iter().any(|target| target == &self.target) {
                continue;
            }
            let desired = self.desired(id, provider, state.current.get(id))?;
            let kind = match state.current.get(id) {
                None => ChangeKind::Add,
                Some(existing) if existing == &desired => ChangeKind::Unchanged,
                Some(_) => ChangeKind::Update,
            };
            managed.insert(id.clone(), desired);
            changes.push(ProviderChange {
                id: id.clone(),
                kind,
            });
        }
        Ok((changes, managed))
    }

    pub fn apply_manifest(
        &self,
        source_path: &Path,
        backup_path: &Path,
        prepared_path: &Path,
        manifest: &Manifest,
    ) -> Result<(), String> {
        validate_manifest_for_target(manifest, &self.target)?;
        let state = self.read(source_path)?;
        let (_, managed) = self.build_plan(manifest, &state)?;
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
        let rendered = self.render(&state.state, &managed)?;
        crate::opencode::write_bytes_new(prepared_path, rendered.as_bytes())?;
        crate::opencode::ensure_source_unchanged(source_path, &original)?;
        crate::opencode::commit_prepared_file_with_rollback(
            prepared_path,
            backup_path,
            source_path,
        )?;
        match self.verify(source_path, &managed) {
            Ok(()) => Ok(()),
            Err(error) => match crate::opencode::restore_file(backup_path, source_path) {
                Ok(()) => Err(format!("verification failed: {error}; backup restored")),
                Err(restore_error) => Err(format!(
                    "verification failed: {error}; rollback failed: {restore_error}"
                )),
            },
        }
    }

    fn invoke(&self, request: Request<'_>) -> Result<Value, String> {
        let input = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
        let mut child = Command::new(&self.program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("failed to start custom adapter: {error}"))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "custom adapter stdin is unavailable".to_string())?;
        stdin
            .write_all(&input)
            .and_then(|_| stdin.write_all(b"\n"))
            .map_err(|error| format!("failed to send custom adapter request: {error}"))?;
        drop(stdin);
        let output = child
            .wait_with_output()
            .map_err(|error| format!("failed to wait for custom adapter: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "custom adapter exited with status {}",
                output.status
            ));
        }
        let response: Response = serde_json::from_slice(&output.stdout)
            .map_err(|_| "custom adapter returned invalid JSON".to_string())?;
        if response.protocol != PROTOCOL_VERSION {
            return Err(format!(
                "custom adapter protocol version {} is unsupported",
                response.protocol
            ));
        }
        if !response.ok {
            return Err(response
                .error
                .unwrap_or_else(|| "custom adapter reported failure".to_string()));
        }
        response
            .result
            .ok_or_else(|| "custom adapter response is missing result".to_string())
    }
}

pub fn validate_manifest_for_target(manifest: &Manifest, target: &str) -> Result<(), String> {
    if !is_valid_target_id(target) {
        return Err(format!("invalid custom target id: {target}"));
    }
    manifest
        .validate_with_extra_targets(&[target])
        .map_err(|errors| {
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

pub fn is_valid_target_id(target: &str) -> bool {
    let mut chars = target.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

fn path_string(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| "custom adapter path is not valid UTF-8".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_custom_target_ids() {
        assert!(is_valid_target_id("myagent"));
        assert!(is_valid_target_id("my-agent-2"));
        assert!(!is_valid_target_id("MyAgent"));
        assert!(!is_valid_target_id("my_agent"));
        assert!(!is_valid_target_id(""));
    }

    #[test]
    fn validates_manifest_against_an_external_target() {
        let manifest = Manifest::from_yaml(
            "version: 1\nproviders:\n  relay:\n    key: env:RELAY_API_KEY\n    targets: [myagent]\n    api: openai-responses\n    baseURL: https://relay.example/v1\n    models:\n      - id: relay-model\n        name: Relay Model\n",
        )
        .expect("custom target manifest should parse");
        validate_manifest_for_target(&manifest, "myagent").expect("custom target should validate");
    }
}
