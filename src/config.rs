use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

const KNOWN_TARGETS: [&str; 3] = ["opencode", "dsh", "codex"];

#[derive(Debug, Deserialize, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Provider {
    pub key: String,
    pub targets: Vec<String>,
    pub api: ApiKind,
    #[serde(rename = "baseURL")]
    pub base_url: String,
    #[serde(rename = "baseURLByTarget")]
    #[serde(default)]
    pub base_url_by_target: HashMap<String, String>,
    pub models: Vec<Model>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub version: u32,                          // 版本号
    pub providers: BTreeMap<String, Provider>, // 提供者
}

impl Manifest {
    /// 创建一个新的 Manifest 实例
    ///
    /// # 返回值
    /// 返回一个初始化后的 Manifest 结构体，版本号为 1，providers 空映射
    pub fn new() -> Self {
        Self {
            version: 1,
            providers: BTreeMap::new(),
        }
    }
    pub fn add_provider(&mut self, id: String, provider: Provider) {
        self.providers.insert(id, provider);
    }

    pub fn find_provider(&self, id: &str) -> Option<&Provider> {
        self.providers.get(id)
    }

    pub fn from_yaml(yaml: &str) -> Result<Self, serde_yaml::Error> {
        // 解析 yaml
        let manifest: Manifest = serde_yaml::from_str(yaml)?;

        Ok(manifest)
    }

    pub fn from_file(path: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let yaml = std::fs::read_to_string(path)?;
        Self::from_yaml(&yaml).map_err(|error| error.into())
    }

    pub fn to_yaml(&self) -> Result<String, serde_yaml::Error> {
        serde_yaml::to_string(self)
    }

    pub fn validate(&self) -> Result<(), Vec<String>> {
        self.validate_with_extra_targets(&[])
    }

    pub fn validate_with_extra_targets(&self, extra_targets: &[&str]) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let is_known_target =
            |target: &str| KNOWN_TARGETS.contains(&target) || extra_targets.contains(&target);

        if self.version != 1 {
            errors.push("version must be 1".to_string());
        }

        for (id, provider) in &self.providers {
            if id.is_empty() {
                errors.push("provider id must not be empty".to_string());
            } else if !id
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphanumeric())
                || !id
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || "._-".contains(character))
            {
                errors.push(format!("provider '{}' has an illegal id", id));
            }

            let key_has_valid_prefix =
                provider.key.starts_with("env:") || provider.key.starts_with("file:");
            let key_name = provider
                .key
                .strip_prefix("env:")
                .or_else(|| provider.key.strip_prefix("file:"));
            if !key_has_valid_prefix || key_name.is_none_or(|name| name.trim().is_empty()) {
                errors.push(format!(
                    "provider '{}' key must use env:NAME or file:NAME",
                    id
                ));
            }

            if provider.targets.is_empty() {
                errors.push(format!("provider '{}' must have at least one target", id));
            }

            for target in &provider.targets {
                if !is_known_target(target) {
                    errors.push(format!("provider '{}' has unknown target '{}'", id, target));
                }
                if target == "codex" && !matches!(provider.api, ApiKind::OpenaiResponses) {
                    errors.push(format!(
                        "provider '{}' codex does not support {}; use openai-responses",
                        id,
                        provider.api.as_str()
                    ));
                }
            }

            if provider.targets.iter().any(|target| target == "codex")
                && crate::codex::is_reserved_id(id)
            {
                errors.push(format!(
                    "provider '{}' is a reserved Codex provider id ({})",
                    id,
                    crate::codex::RESERVED_IDS.join(", ")
                ));
            }

            if provider.base_url.trim().is_empty() {
                errors.push(format!("provider '{}' baseURL must not be empty", id));
            }

            for (target, url) in &provider.base_url_by_target {
                if target.trim().is_empty() {
                    errors.push(format!(
                        "provider '{}' baseURLByTarget target must not be empty",
                        id
                    ));
                } else if !is_known_target(target) {
                    errors.push(format!(
                        "provider '{}' baseURLByTarget has unknown target '{}'",
                        id, target
                    ));
                } else if !provider.targets.iter().any(|item| item == target) {
                    errors.push(format!(
                        "provider '{}' baseURLByTarget target '{}' is not listed in targets",
                        id, target
                    ));
                }

                if url.trim().is_empty() {
                    errors.push(format!(
                        "provider '{}' baseURLByTarget.{} must not be empty",
                        id, target
                    ));
                }
            }

            if provider.models.is_empty() {
                errors.push(format!("provider '{}' must have at least one model", id));
            }

            let mut model_ids = HashSet::new();
            for model in &provider.models {
                if model.id.trim().is_empty() {
                    errors.push(format!(
                        "provider '{}' contains a model with an empty id",
                        id
                    ));
                }

                if !model.id.trim().is_empty() && !model_ids.insert(&model.id) {
                    errors.push(format!(
                        "provider '{}' has duplicate model id '{}'",
                        id, model.id
                    ));
                }

                if model.name.trim().is_empty() {
                    errors.push(format!(
                        "provider '{}' contains a model with an empty name",
                        id
                    ));
                }
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum ApiKind {
    #[serde(rename = "openai-completions")]
    OpenaiCompletions, // Openai
    #[serde(rename = "openai-responses")]
    OpenaiResponses, // Openai
    #[serde(rename = "anthropic-messages")]
    AnthropicMessages, // Anthropic
}

impl ApiKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenaiCompletions => "openai-completions",
            Self::OpenaiResponses => "openai-responses",
            Self::AnthropicMessages => "anthropic-messages",
        }
    }
}

// 测试模块
#[cfg(test)]

mod tests {
    //use std::assert_matches;

    use super::*;

    fn valid_test_manifest() -> Manifest {
        Manifest::from_yaml(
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
        .unwrap()
    }

    #[test]
    fn new_manifest_is_empty() {
        let manifest = Manifest::new();

        assert_eq!(manifest.version, 1);
        assert_eq!(manifest.providers.len(), 0);
        //assert!(manifest.providers.is_empty()); 可替换
    }

    #[test]
    fn missing_provider_is_none() {
        let manifest = Manifest::new();
        let result = manifest.find_provider("missing-provider");

        assert!(result.is_none());
    }

    #[test]
    fn add_provider_then_find_it() {
        let mut manifest = Manifest::new();
        let provider = Provider {
            key: String::from("file:TEST_API_KEY"),
            targets: vec!["test".to_string()],
            api: ApiKind::OpenaiCompletions,
            base_url: String::from("https://api.openai.com/v1"),
            base_url_by_target: HashMap::new(),
            models: vec![],
        };
        manifest.add_provider(String::from("test-provider"), provider);
        let result = manifest.find_provider("test-provider");

        assert!(result.is_some());

        let provider = result.unwrap();
        assert_eq!(provider.key, "file:TEST_API_KEY");
    }

    #[test]
    fn yaml_can_create_manifest_with_provider() {
        let yaml = r#"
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
"#;
        let manifest = Manifest::from_yaml(yaml).unwrap();
        let provider = manifest.find_provider("test-provider").unwrap();

        assert_eq!(provider.key, "file:TEST_API_KEY");
    }

    #[test]
    fn yaml_can_create_manifest_without_base_url_by_target() {
        let yaml = r#"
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
"#;
        let manifest = Manifest::from_yaml(yaml).unwrap();
        let provider = manifest.find_provider("test-provider").unwrap();

        assert!(provider.base_url_by_target.is_empty());
    }

    #[test]
    fn yaml_can_create_manifest_multi_base_url_by_target() {
        let yaml = r#"
version: 1
providers:
  test-provider:
    key: file:TEST_API_KEY
    targets:
      - opencode
      - dsh
    api: openai-completions
    baseURL: https://api.example.com/v1
    baseURLByTarget:
      opencode: https://opencode.example.com/v1
      dsh: https://dsh.example.com/v1
    models:
      - id: test-model
        name: Test Model
"#;
        let manifest = Manifest::from_yaml(yaml).unwrap();
        let provider = manifest.find_provider("test-provider").unwrap();

        assert_eq!(provider.base_url_by_target.len(), 2);
        assert_eq!(
            provider.base_url_by_target.get("opencode").unwrap(),
            &"https://opencode.example.com/v1"
        );
        assert_eq!(
            provider.base_url_by_target.get("dsh").unwrap(),
            &"https://dsh.example.com/v1"
        );
    }

    #[test]
    fn file_can_create_manifest() {
        let manifest = Manifest::from_file("tests/fixtures/minimal.yaml").unwrap();

        assert_eq!(manifest.version, 1);
        assert!(manifest.find_provider("test-provider").is_some());
    }

    #[test]
    fn file_notfound_returns_error() {
        let result = Manifest::from_file("tests/fixtures/notfound.yaml");

        assert!(result.is_err());
    }

    #[test]
    fn manifest_to_yaml() {
        let mut manifest = Manifest::new();
        let provider = Provider {
            key: String::from("file:TEST_API_KEY"),
            targets: vec!["test".to_string()],
            api: ApiKind::OpenaiCompletions,
            base_url: "https://api.example.com/v1".to_string(),
            base_url_by_target: HashMap::new(),
            models: vec![],
        };
        manifest.add_provider(String::from("test-provider"), provider);

        let yaml = manifest.to_yaml().unwrap();

        assert!(yaml.contains("version: 1"));
        assert!(yaml.contains("test-provider:"));
        assert!(yaml.contains("baseURL:"));
        assert!(yaml.contains("openai-completions"));
    }

    #[test]
    fn yaml_to_manifest_to_yaml() {
        let yaml = r#"
version: 1
providers:
  test-provider:
    key: file:TEST_API_KEY
    targets:
      - opencode
      - dsh
    api: openai-completions
    baseURL: https://api.example.com/v1
    baseURLByTarget:
      opencode: https://opencode.example.com/v1
      dsh: https://dsh.example.com/v1
    models:
      - id: test-model
        name: Test Model
"#;
        let manifest = Manifest::from_yaml(yaml).unwrap();
        let yaml2 = manifest.to_yaml().unwrap();
        let manifest2 = Manifest::from_yaml(&yaml2).unwrap();

        assert_eq!(manifest2.version, 1);
        assert!(manifest2.find_provider("test-provider").is_some());
        assert_eq!(
            manifest2.providers.get("test-provider").unwrap().key,
            "file:TEST_API_KEY"
        );
        assert_eq!(
            manifest2.providers.get("test-provider").unwrap().base_url,
            "https://api.example.com/v1"
        );
        assert_eq!(
            manifest2
                .providers
                .get("test-provider")
                .unwrap()
                .base_url_by_target
                .get("opencode")
                .unwrap(),
            "https://opencode.example.com/v1"
        );

        assert_eq!(
            manifest2
                .providers
                .get("test-provider")
                .unwrap()
                .base_url_by_target
                .get("dsh")
                .unwrap(),
            "https://dsh.example.com/v1"
        );
    }

    #[test]
    fn valid_manifest_passes_validation() {
        let manifest = valid_test_manifest();

        assert!(manifest.validate().is_ok());
    }

    #[test]
    fn invalid_version_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest.version = 2;

        assert!(manifest.validate().is_err());
    }

    #[test]
    fn provider_without_models_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .unwrap()
            .models
            .clear();

        assert!(manifest.validate().is_err());
    }

    #[test]
    fn invalid_key_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest.providers.get_mut("test-provider").unwrap().key = "INVALID_KEY".to_string();

        let errors = manifest.validate().unwrap_err();

        assert!(errors.iter().any(|error| error.contains("key must use")));
    }

    #[test]
    fn empty_targets_are_rejected() {
        let mut manifest = valid_test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .unwrap()
            .targets
            .clear();

        let errors = manifest.validate().unwrap_err();

        assert!(
            errors
                .iter()
                .any(|error| error.contains("at least one target"))
        );
    }

    #[test]
    fn empty_base_url_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .unwrap()
            .base_url = "  ".to_string();

        let errors = manifest.validate().unwrap_err();

        assert!(
            errors
                .iter()
                .any(|error| error.contains("baseURL must not be empty"))
        );
    }

    #[test]
    fn empty_model_fields_are_rejected() {
        let mut manifest = valid_test_manifest();
        let model = &mut manifest.providers.get_mut("test-provider").unwrap().models[0];
        model.id = " ".to_string();
        model.name = String::new();

        let errors = manifest.validate().unwrap_err();

        assert!(
            errors
                .iter()
                .any(|error| error.contains("model with an empty id"))
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("model with an empty name"))
        );
    }

    #[test]
    fn unknown_target_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .unwrap()
            .targets
            .push("unknown-target".to_string());

        let errors = manifest.validate().unwrap_err();

        assert!(
            errors
                .iter()
                .any(|error| error.contains("unknown target 'unknown-target'"))
        );
    }

    #[test]
    fn empty_target_override_url_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .unwrap()
            .base_url_by_target
            .insert("opencode".to_string(), " ".to_string());

        let errors = manifest.validate().unwrap_err();

        assert!(
            errors
                .iter()
                .any(|error| error.contains("baseURLByTarget.opencode must not be empty"))
        );
    }

    #[test]
    fn unlisted_target_override_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .unwrap()
            .base_url_by_target
            .insert("dsh".to_string(), "https://dsh.example.com/v1".to_string());

        let errors = manifest.validate().unwrap_err();

        assert!(
            errors
                .iter()
                .any(|error| error.contains("is not listed in targets"))
        );
    }

    #[test]
    fn duplicate_model_id_is_rejected() {
        let mut manifest = valid_test_manifest();
        manifest
            .providers
            .get_mut("test-provider")
            .unwrap()
            .models
            .push(Model {
                id: "test-model".to_string(),
                name: "Another Test Model".to_string(),
            });

        let errors = manifest.validate().unwrap_err();

        assert!(
            errors
                .iter()
                .any(|error| error.contains("duplicate model id 'test-model'"))
        );
    }
}
