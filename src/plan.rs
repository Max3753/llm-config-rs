use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum ChangeKind {
    Add,
    Update,
    Unchanged,
}

#[derive(Debug, PartialEq)]
pub struct ProviderChange {
    pub id: String,
    pub kind: ChangeKind,
}

pub fn build_plan(
    manifest: &crate::config::Manifest,
    current: &serde_json::Map<String, Value>,
) -> Result<Vec<ProviderChange>, String> {
    let mut changes = Vec::new();

    for (id, provider) in &manifest.providers {
        if !provider.targets.iter().any(|target| target == "opencode") {
            continue;
        }
        let desired = crate::opencode::desired_provider(provider)?;

        let kind = match current.get(id) {
            None => ChangeKind::Add,
            Some(existing) if crate::opencode::provider_matches_desired(existing, &desired) => {
                ChangeKind::Unchanged
            }
            Some(_) => ChangeKind::Update,
        };

        changes.push(ProviderChange {
            id: id.clone(),
            kind,
        });
    }

    Ok(changes)
}

pub fn build_dsh_plan(
    manifest: &crate::config::Manifest,
    state: &crate::dsh::DshState,
) -> Result<Vec<ProviderChange>, String> {
    let desired = crate::dsh::desired_providers(manifest, state)?;
    let block_names = state
        .blocks
        .iter()
        .map(|block| block.name.as_str())
        .collect::<std::collections::HashSet<_>>();
    let mut changes = Vec::new();

    for (id, desired_provider) in desired {
        if state.current.contains_key(&id) && !block_names.contains(id.as_str()) {
            return Err(format!(
                "dsh: managed provider '{id}' exists in the file but has no locatable block"
            ));
        }

        let kind = match state.current.get(&id) {
            None => ChangeKind::Add,
            Some(existing) if existing == &desired_provider => ChangeKind::Unchanged,
            Some(_) => ChangeKind::Update,
        };

        changes.push(ProviderChange { id, kind });
    }

    Ok(changes)
}

pub fn build_codex_plan(
    manifest: &crate::config::Manifest,
    state: &crate::codex::CodexState,
) -> Result<Vec<ProviderChange>, String> {
    let desired = crate::codex::desired_providers(manifest, state)?;
    Ok(desired
        .into_iter()
        .map(|(id, desired_provider)| {
            let kind = match state.current.get(&id) {
                None => ChangeKind::Add,
                Some(existing) if existing == &desired_provider => ChangeKind::Unchanged,
                Some(_) => ChangeKind::Update,
            };
            ProviderChange { id, kind }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_manifest() -> crate::config::Manifest {
        crate::config::Manifest::from_yaml(
            r#"
version: 1
providers:
  test-provider:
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
        .expect("manifest fixture should parse")
    }

    #[test]
    fn plan_reports_missing_provider_as_add() {
        let manifest = test_manifest();
        let current = serde_json::Map::new();

        let changes = build_plan(&manifest, &current).expect("plan should succeed");

        assert_eq!(
            changes,
            vec![ProviderChange {
                id: "test-provider".to_string(),
                kind: ChangeKind::Add,
            }]
        );
    }

    #[test]
    fn plan_reports_equal_provider_as_unchanged() {
        let manifest = test_manifest();
        let provider = manifest
            .find_provider("test-provider")
            .expect("provider should exist");
        let desired = crate::opencode::desired_provider(provider)
            .expect("provider conversion should succeed");
        let mut current = serde_json::Map::new();
        current.insert("test-provider".to_string(), desired);

        let changes = build_plan(&manifest, &current).expect("plan should succeed");

        assert_eq!(changes[0].kind, ChangeKind::Unchanged);
    }

    #[test]
    fn plan_reports_different_provider_as_update() {
        let manifest = test_manifest();
        let mut current = serde_json::Map::new();
        current.insert(
            "test-provider".to_string(),
            serde_json::json!({"npm": "different-provider"}),
        );

        let changes = build_plan(&manifest, &current).expect("plan should succeed");

        assert_eq!(changes[0].kind, ChangeKind::Update);
    }

    #[test]
    fn plan_ignores_provider_without_opencode_target() {
        let manifest = crate::config::Manifest::from_yaml(
            r#"
version: 1
providers:
  dsh-provider:
    key: file:TEST_API_KEY
    targets:
      - dsh
    api: openai-completions
    baseURL: https://api.example.com/v1
    models:
      - id: test-model
        name: Test Model
"#,
        )
        .expect("manifest fixture should parse");
        let current = serde_json::Map::new();

        let changes = build_plan(&manifest, &current).expect("plan should succeed");

        assert!(changes.is_empty());
    }

    #[test]
    fn plan_returns_error_when_provider_conversion_fails() {
        let mut manifest = test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .expect("provider should exist")
            .key = "literal-secret".to_string();
        let current = serde_json::Map::new();

        let error = build_plan(&manifest, &current).expect_err("plan should fail");

        assert_eq!(error, "key must use env:NAME or file:NAME");
    }

    #[test]
    fn dsh_plan_reports_missing_provider_as_add() {
        let manifest = crate::config::Manifest::from_yaml(
            r#"
version: 1
providers:
  dsh-provider:
    key: file:TEST_DSH_API_KEY
    targets:
      - dsh
    api: openai-completions
    baseURL: https://api.example.invalid
    models:
      - id: test-model
        name: Test Model
"#,
        )
        .expect("manifest should parse");
        let state = crate::dsh::parse(include_str!("../tests/fixtures/dsh-profile.yaml"))
            .expect("dsh fixture should parse");

        let changes = build_dsh_plan(&manifest, &state).expect("dsh plan should succeed");

        assert_eq!(
            changes,
            vec![ProviderChange {
                id: "dsh-provider".to_string(),
                kind: ChangeKind::Add,
            }]
        );
    }

    #[test]
    fn dsh_plan_reports_matching_provider_as_unchanged() {
        let manifest = crate::config::Manifest::from_yaml(
            r#"
version: 1
providers:
  managed-provider:
    key: env:TEST_DSH_API_KEY
    targets:
      - dsh
    api: openai-completions
    baseURL: https://api.example.invalid
    models:
      - id: test-model
        name: Test Model
"#,
        )
        .expect("manifest should parse");
        let raw = include_str!("../tests/fixtures/dsh-profile.yaml").replace(
            "        apiKeyEnv: TEST_DSH_API_KEY\n        baseURL: https://api.example.invalid\n        extensionField: keep-me",
            "        apiKeyEnv: TEST_DSH_API_KEY\n        api: openai-completions\n        baseURL: https://api.example.invalid\n        models:\n          - id: test-model\n            name: Test Model\n        extensionField: keep-me",
        );
        let state = crate::dsh::parse(&raw).expect("dsh fixture should parse");

        let changes = build_dsh_plan(&manifest, &state).expect("dsh plan should succeed");

        assert_eq!(changes[0].kind, ChangeKind::Unchanged);
    }

    #[test]
    fn dsh_plan_reports_different_provider_as_update() {
        let manifest = crate::config::Manifest::from_yaml(
            r#"
version: 1
providers:
  managed-provider:
    key: env:NEW_DSH_API_KEY
    targets:
      - dsh
    api: openai-completions
    baseURL: https://api.example.invalid
    models:
      - id: test-model
        name: Test Model
"#,
        )
        .expect("manifest should parse");
        let state = crate::dsh::parse(include_str!("../tests/fixtures/dsh-profile.yaml"))
            .expect("dsh fixture should parse");

        let changes = build_dsh_plan(&manifest, &state).expect("dsh plan should succeed");

        assert_eq!(changes[0].kind, ChangeKind::Update);
    }
}
