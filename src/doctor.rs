use std::env;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct DoctorReport {
    pub manifest_paths: Vec<PathBuf>,
    pub opencode_paths: Vec<PathBuf>,
    pub dsh_paths: Vec<PathBuf>,
    pub codex_paths: Vec<PathBuf>,
    pub keys_dir: Option<PathBuf>,
    pub dsh_home: Option<PathBuf>,
}

impl DoctorReport {
    pub fn target_paths(&self, target: &str) -> &[PathBuf] {
        match target {
            "opencode" => &self.opencode_paths,
            "dsh" => &self.dsh_paths,
            "codex" => &self.codex_paths,
            _ => &[],
        }
    }

    pub fn first_target_path(&self, target: &str) -> Option<&Path> {
        self.target_paths(target).first().map(PathBuf::as_path)
    }
}

pub fn discover() -> DoctorReport {
    let home = user_home();
    let dsh_home = env::var_os("DSH_HOME").map(PathBuf::from);
    let mut report = DoctorReport {
        manifest_paths: Vec::new(),
        opencode_paths: Vec::new(),
        dsh_paths: Vec::new(),
        codex_paths: Vec::new(),
        keys_dir: home
            .as_ref()
            .map(|path| path.join(".llmcfg").join("keys"))
            .filter(|path| path.is_dir()),
        dsh_home: dsh_home.clone(),
    };

    let mut manifest_candidates = vec![
        PathBuf::from("llm.config.yaml"),
        PathBuf::from("llm.config.yml"),
        PathBuf::from("manifest.yaml"),
        PathBuf::from("manifest.yml"),
    ];
    if let Some(home) = &home {
        manifest_candidates.extend([
            home.join(".llmcfg").join("manifest.yaml"),
            home.join(".llmcfg").join("manifest.yml"),
            home.join(".config")
                .join("llm-config-rs")
                .join("manifest.yaml"),
            home.join(".config")
                .join("llm-config-rs")
                .join("manifest.yml"),
        ]);
    }
    report.manifest_paths = existing_paths(manifest_candidates);

    if let Some(home) = &home {
        report.opencode_paths = existing_paths([
            home.join(".config").join("opencode").join("opencode.json"),
            home.join(".config").join("opencode").join("opencode.jsonc"),
        ]);
        report.codex_paths = existing_paths([codex_home(home).join("config.toml")]);
    }

    if let Some(dsh_home) = &dsh_home {
        report.dsh_paths = discover_dsh_paths(dsh_home);
    }

    report
}

fn user_home() -> Option<PathBuf> {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
}

fn codex_home(home: &Path) -> PathBuf {
    env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"))
}

fn existing_paths<I>(paths: I) -> Vec<PathBuf>
where
    I: IntoIterator<Item = PathBuf>,
{
    paths.into_iter().filter(|path| path.is_file()).collect()
}

fn discover_dsh_paths(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    collect_dsh_candidates(&root.join("profiles"), &mut paths, 0);
    paths
}

fn collect_dsh_candidates(directory: &Path, paths: &mut Vec<PathBuf>, depth: usize) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dsh_candidates(&path, paths, depth + 1);
            continue;
        }
        let is_yaml = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension, "yaml" | "yml"));
        if !is_yaml {
            continue;
        }
        let Ok(metadata) = path.metadata() else {
            continue;
        };
        if metadata.len() > 2 * 1024 * 1024 {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&path) else {
            continue;
        };
        if contents.lines().any(|line| line.trim() == "llm-pi-ai:") {
            paths.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DoctorReport, existing_paths};
    use std::path::PathBuf;

    #[test]
    fn target_paths_are_selected() {
        let path = PathBuf::from("opencode.json");
        let report = DoctorReport {
            opencode_paths: vec![path.clone()],
            ..DoctorReport::default()
        };

        assert_eq!(report.first_target_path("opencode"), Some(path.as_path()));
        assert!(report.target_paths("unknown").is_empty());
    }

    #[test]
    fn existing_paths_filters_missing_files() {
        let paths = existing_paths([
            PathBuf::from("this-path-should-not-exist"),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
        ]);

        assert_eq!(paths.len(), 1);
        assert!(paths[0].ends_with("Cargo.toml"));
    }
}
