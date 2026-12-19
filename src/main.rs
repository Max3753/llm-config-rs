use llm_config_rs::opencode::apply_manifest;
use llm_config_rs::opencode::read_providers;
use llm_config_rs::opencode::restore_backup;
use llm_config_rs::plan::{
    ChangeKind, ProviderChange, build_codex_plan, build_dsh_plan, build_plan,
};
use llm_config_rs::probe::{
    KeySources, ProbeStatus, TcpProbeClient, probe_manifest_file, probe_manifest_file_deep,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use llm_config_rs::config::Manifest;
use llm_config_rs::config::Provider;

enum Command {
    Validate {
        path: String,
    },
    List {
        path: String,
    },
    Show {
        path: String,
        provider_id: String,
    },
    DetectPath {
        path: String,
    },
    DetectTarget {
        target: String,
    },
    Doctor,
    Help,
    Plan {
        target: String,
        adapter_path: Option<String>,
        manifest_path: String,
        config_path: String,
    },
    Apply {
        target: String,
        adapter_path: Option<String>,
        manifest_path: String,
        config_path: String,
        backup_path: String,
        prepared_path: String,
    },
    Restore {
        target: String,
        backup_path: String,
        config_path: String,
    },
    SecretsCheck {
        manifest_path: String,
    },
    Probe {
        target: Option<String>,
        manifest_path: String,
        deep: bool,
    },
    Gui {
        manifest_path: String,
    },
}

fn usage() -> &'static str {
    "usage:\n  llm-config-rs validate <manifest-path>\n  llm-config-rs list <manifest-path>\n  llm-config-rs show <manifest-path> <provider-id>\n  llm-config-rs detect <config-path>\n  llm-config-rs detect --target <target>\n  llm-config-rs doctor\n  llm-config-rs plan <manifest-path> <opencode-config-path>\n  llm-config-rs plan --target dsh <manifest-path> <dsh-config-path>\n  llm-config-rs plan --target codex <manifest-path> <codex-config-path>\n  llm-config-rs plan --target <custom> --adapter <program> <manifest-path> <config-path>\n  llm-config-rs apply --yes <manifest-path> <opencode-config-path> <backup-path> <prepared-path>\n  llm-config-rs apply --yes --target dsh <manifest-path> <dsh-config-path> <backup-path> <prepared-path>\n  llm-config-rs apply --yes --target codex <manifest-path> <codex-config-path> <backup-path> <prepared-path>\n  llm-config-rs apply --yes --target <custom> --adapter <program> <manifest-path> <config-path> <backup-path> <prepared-path>\n  llm-config-rs restore --yes <backup-path> <opencode-config-path>\n  llm-config-rs restore --yes --target dsh <backup-path> <dsh-config-path>\n  llm-config-rs restore --yes --target codex <backup-path> <codex-config-path>\n  llm-config-rs secrets check <manifest-path>\n  llm-config-rs probe [--deep] <manifest-path>\n  llm-config-rs probe [--deep] --target <target> <manifest-path>\n  llm-config-rs gui [manifest-path]"
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    if args.len() == 1 {
        return Ok(Command::Gui {
            manifest_path: String::new(),
        });
    }
    if args.len() < 2 {
        return Err(usage().to_string());
    }

    if args.len() == 2 && (args[1] == "--help" || args[1] == "help") {
        return Ok(Command::Help);
    }

    let command = args[1].as_str();

    match command {
        "validate" | "list" if args.len() != 3 => Err(usage().to_string()),
        "validate" => Ok(Command::Validate {
            path: args[2].clone(),
        }),
        "list" => Ok(Command::List {
            path: args[2].clone(),
        }),
        "show" => {
            if args.len() != 4 {
                return Err(usage().to_string());
            }

            Ok(Command::Show {
                path: args[2].clone(),
                provider_id: args[3].clone(),
            })
        }
        "detect" if args.len() == 4 && args[2] == "--target" => Ok(Command::DetectTarget {
            target: args[3].clone(),
        }),
        "detect" if args.len() == 3 && args[2] != "--target" => Ok(Command::DetectPath {
            path: args[2].clone(),
        }),
        "detect" => Err(usage().to_string()),
        "doctor" if args.len() == 2 => Ok(Command::Doctor),
        "doctor" => Err(usage().to_string()),
        "plan" => {
            if args.len() == 4 {
                return Ok(Command::Plan {
                    target: "opencode".to_string(),
                    adapter_path: None,
                    manifest_path: args[2].clone(),
                    config_path: args[3].clone(),
                });
            }
            if args.len() == 6 && args[2] == "--target" {
                return Ok(Command::Plan {
                    target: args[3].clone(),
                    adapter_path: None,
                    manifest_path: args[4].clone(),
                    config_path: args[5].clone(),
                });
            }
            if args.len() != 8 || args[2] != "--target" || args[4] != "--adapter" {
                return Err(usage().to_string());
            }

            Ok(Command::Plan {
                target: args[3].clone(),
                adapter_path: Some(args[5].clone()),
                manifest_path: args[6].clone(),
                config_path: args[7].clone(),
            })
        }
        "apply" => {
            if args.len() == 7 && args[2] == "--yes" {
                return Ok(Command::Apply {
                    target: "opencode".to_string(),
                    adapter_path: None,
                    manifest_path: args[3].clone(),
                    config_path: args[4].clone(),
                    backup_path: args[5].clone(),
                    prepared_path: args[6].clone(),
                });
            }
            if args.len() == 9 && args[2] == "--yes" && args[3] == "--target" {
                return Ok(Command::Apply {
                    target: args[4].clone(),
                    adapter_path: None,
                    manifest_path: args[5].clone(),
                    config_path: args[6].clone(),
                    backup_path: args[7].clone(),
                    prepared_path: args[8].clone(),
                });
            }
            if args.len() != 11
                || args[2] != "--yes"
                || args[3] != "--target"
                || args[5] != "--adapter"
            {
                return Err(usage().to_string());
            }

            Ok(Command::Apply {
                target: args[4].clone(),
                adapter_path: Some(args[6].clone()),
                manifest_path: args[7].clone(),
                config_path: args[8].clone(),
                backup_path: args[9].clone(),
                prepared_path: args[10].clone(),
            })
        }
        "restore" => {
            if args.len() == 5 && args[2] == "--yes" {
                return Ok(Command::Restore {
                    target: "opencode".to_string(),
                    backup_path: args[3].clone(),
                    config_path: args[4].clone(),
                });
            }
            if args.len() != 7 || args[2] != "--yes" || args[3] != "--target" {
                return Err(usage().to_string());
            }

            Ok(Command::Restore {
                target: args[4].clone(),
                backup_path: args[5].clone(),
                config_path: args[6].clone(),
            })
        }
        "secrets" if args.len() == 4 && args[2] == "check" => Ok(Command::SecretsCheck {
            manifest_path: args[3].clone(),
        }),
        "secrets" => Err(usage().to_string()),
        "probe" => parse_probe_args(args),
        "gui" if args.len() == 2 => Ok(Command::Gui {
            manifest_path: String::new(),
        }),
        "gui" if args.len() == 3 => Ok(Command::Gui {
            manifest_path: args[2].clone(),
        }),
        "gui" => Err(usage().to_string()),
        _ => Err(format!("unknown command: {command}\n{}", usage())),
    }
}

fn parse_probe_args(args: &[String]) -> Result<Command, String> {
    let mut deep = false;
    let mut position = 2;
    if args.get(position).is_some_and(|value| value == "--deep") {
        deep = true;
        position += 1;
    }

    if args.get(position).is_some_and(|value| value == "--target") {
        if args.len() != position + 3 {
            return Err(usage().to_string());
        }
        return Ok(Command::Probe {
            target: Some(args[position + 1].clone()),
            manifest_path: args[position + 2].clone(),
            deep,
        });
    }

    if args.len() == position + 1 {
        return Ok(Command::Probe {
            target: None,
            manifest_path: args[position].clone(),
            deep,
        });
    }

    Err(usage().to_string())
}

fn load_manifest(path: &str) -> Result<Manifest, String> {
    match Manifest::from_file(path) {
        Ok(manifest) => Ok(manifest),
        Err(error) => Err(format!("failed to read manifest: {error}")),
    }
}

fn validate_manifest(manifest: &Manifest) -> Result<(), String> {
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

fn print_plan(changes: &[ProviderChange]) {
    println!("plan:");

    if changes.is_empty() {
        println!("no changes");
        return;
    }

    for change in changes {
        let action = match change.kind {
            ChangeKind::Add => "add",
            ChangeKind::Update => "update",
            ChangeKind::Unchanged => "unchanged",
        };

        println!("- {}: {}", change.id, action);
    }
}

fn run_validate(manifest: &Manifest) -> Result<(), String> {
    validate_manifest(manifest)?;

    println!("manifest is valid");
    println!("providers: {}", manifest.providers.len());

    Ok(())
}

fn run_show_provider(provider: &Provider) {
    println!("  key: {}", provider.key);
    for (target, key) in &provider.key_by_target {
        println!("  key[{target}]: {key}");
    }
    println!("  targets: {}", provider.targets.join(", "));
    println!(
        "  api: {}",
        provider
            .api
            .map(|api| api.as_str())
            .or(provider.preset.as_deref())
            .unwrap_or("not specified")
    );
    println!(
        "  baseURL: {}",
        provider.base_url.as_deref().unwrap_or("provided by preset")
    );
    for (target, url) in &provider.base_url_by_target {
        println!("  baseURL[{target}]: {url}");
    }
    println!("  models: {}", provider.models.len());

    for model in &provider.models {
        println!("    - {} ({})", model.id, model.name);
    }
}

fn run_list(manifest: &Manifest) {
    println!("providers: {}", manifest.providers.len());

    for (id, provider) in &manifest.providers {
        println!();
        println!("- {}", id);
        run_show_provider(provider);
    }
}

fn run_show(manifest: &Manifest, provider_id: &str) -> Result<(), String> {
    match manifest.find_provider(provider_id) {
        Some(provider) => {
            println!("provider: {provider_id}");
            run_show_provider(provider);
            Ok(())
        }
        None => Err(format!("provider not found: {provider_id}")),
    }
}

fn run_detect(path: &str) {
    let target = Path::new(path);
    if target.exists() {
        println!("config found: {}", target.display());
    } else {
        println!("config not found: {}", target.display());
    }
}

fn run_apply(
    target: &str,
    adapter_path: Option<&str>,
    manifest_path: &str,
    config_path: &str,
    backup_path: &str,
    prepared_path: &str,
) -> Result<(), String> {
    let manifest = load_manifest(manifest_path)?;

    let changes = match target {
        "opencode" => {
            validate_manifest(&manifest)?;
            let current = read_providers(Path::new(config_path))
                .map_err(|error| format!("failed to read OpenCode config: {error}"))?;
            build_plan(&manifest, &current)?
        }
        "dsh" => {
            validate_manifest(&manifest)?;
            let state = llm_config_rs::dsh::read(Path::new(config_path))
                .map_err(|error| format!("failed to read dsh config: {error}"))?;
            build_dsh_plan(&manifest, &state)?
        }
        "codex" => {
            validate_manifest(&manifest)?;
            let state = llm_config_rs::codex::read(Path::new(config_path))
                .map_err(|error| format!("failed to read Codex config: {error}"))?;
            build_codex_plan(&manifest, &state)?
        }
        _ => {
            let adapter = custom_adapter(target, adapter_path)?;
            let state = adapter.read(Path::new(config_path))?;
            adapter.build_plan(&manifest, &state)?.0
        }
    };

    let has_changes = changes
        .iter()
        .any(|change| !matches!(change.kind, ChangeKind::Unchanged));

    if !has_changes {
        println!("no changes");
        return Ok(());
    }

    print_plan(&changes);

    match target {
        "opencode" => apply_manifest(
            Path::new(config_path),
            Path::new(backup_path),
            Path::new(prepared_path),
            &manifest,
        )?,
        "dsh" => llm_config_rs::dsh::apply_manifest(
            Path::new(config_path),
            Path::new(backup_path),
            Path::new(prepared_path),
            &manifest,
        )?,
        "codex" => llm_config_rs::codex::apply_manifest(
            Path::new(config_path),
            Path::new(backup_path),
            Path::new(prepared_path),
            &manifest,
        )?,
        _ => custom_adapter(target, adapter_path)?.apply_manifest(
            Path::new(config_path),
            Path::new(backup_path),
            Path::new(prepared_path),
            &manifest,
        )?,
    }

    println!("apply complete");
    println!("backup: {}", backup_path);
    println!("prepared: {}", prepared_path);

    Ok(())
}

fn run_restore(target: &str, backup_path: &str, config_path: &str) -> Result<(), String> {
    match target {
        "opencode" => restore_backup(Path::new(backup_path), Path::new(config_path))?,
        "dsh" => {
            llm_config_rs::dsh::restore_backup(Path::new(backup_path), Path::new(config_path))?
        }
        "codex" => {
            llm_config_rs::codex::restore_backup(Path::new(backup_path), Path::new(config_path))?
        }
        _ => return Err(format!("unsupported target: {target}")),
    }

    println!("restore complete");
    println!("source: {}", backup_path);
    println!("target: {}", config_path);

    Ok(())
}

fn run_secrets_check(manifest_path: &str) -> Result<(), String> {
    let manifest = load_manifest(manifest_path)?;
    validate_manifest(&manifest)?;

    let manifest_parent = Path::new(manifest_path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let secrets_file = manifest_parent.join("secrets.env");
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    let keys_dir = home.as_ref().map(|path| path.join(".llmcfg").join("keys"));
    let dsh_root = std::env::var_os("DSH_HOME").map(PathBuf::from);
    let environment_names = llm_config_rs::secrets::process_environment_names_for_cli();
    let report = llm_config_rs::secrets::check_manifest(
        &manifest,
        llm_config_rs::secrets::CheckOptions {
            secrets_file: &secrets_file,
            keys_dir: keys_dir.as_deref(),
            dsh_root: dsh_root.as_deref(),
            environment_names: &environment_names,
        },
    )?;

    println!(
        "secrets.env: {}",
        if report.secrets_file_present {
            "present"
        } else {
            "missing"
        }
    );
    for row in report.rows {
        let source_status = if !row.secrets_file_entry {
            "missing"
        } else if row.secrets_file_filled {
            "filled"
        } else {
            "empty"
        };
        println!(
            "- {}: {} ({}) secrets.env={}, env={}, opencode={}, dsh={}",
            row.provider_id,
            row.name,
            row.channel,
            source_status,
            if row.environment_present {
                "present"
            } else {
                "missing"
            },
            format_target_status(row.opencode_ready),
            format_target_status(row.dsh_ready)
        );
    }
    for warning in report.warnings {
        println!("warning: {warning}");
    }

    Ok(())
}

fn format_target_status(status: Option<bool>) -> &'static str {
    match status {
        Some(true) => "ready",
        Some(false) => "missing",
        None => "not-applicable",
    }
}

fn run_probe(target: Option<&str>, manifest_path: &str, deep: bool) -> Result<(), String> {
    if let Some(target) = target
        && !matches!(target, "opencode" | "dsh" | "codex")
    {
        return Err(format!("unsupported target: {target}"));
    }

    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    let keys_dir = home.as_ref().map(|path| path.join(".llmcfg").join("keys"));
    let dsh_root = std::env::var_os("DSH_HOME").map(PathBuf::from);
    let environment = std::env::vars().collect::<BTreeMap<_, _>>();
    let sources = KeySources {
        keys_dir: keys_dir.as_deref(),
        dsh_root: dsh_root.as_deref(),
        environment: &environment,
    };
    let results = if deep {
        probe_manifest_file_deep(
            Path::new(manifest_path),
            target,
            &TcpProbeClient::default(),
            std::time::Duration::from_secs(10),
            sources,
        )?
    } else {
        probe_manifest_file(
            Path::new(manifest_path),
            target,
            &TcpProbeClient::default(),
            std::time::Duration::from_secs(10),
            sources,
        )?
    };

    println!("probe:");
    if results.is_empty() {
        println!("no endpoints");
        return Ok(());
    }

    for result in results {
        let target = result
            .target
            .as_deref()
            .map(|value| format!(" target={value}"))
            .unwrap_or_default();
        let status = match result.status {
            ProbeStatus::Accepted => "accepted",
            ProbeStatus::BadKey => "bad-key",
            ProbeStatus::NoEndpoint => "no-endpoint",
            ProbeStatus::HttpError => "http-error",
            ProbeStatus::Unreachable => "unreachable",
            ProbeStatus::Unsupported => "unsupported",
            ProbeStatus::InvalidEndpoint => "invalid-endpoint",
            ProbeStatus::MissingKey => "skipped-missing-key",
            ProbeStatus::StreamCut => "stream-cut",
        };
        let key_accepted = match result.key_accepted {
            Some(true) => "accepted",
            Some(false) => "rejected",
            None => "unknown",
        };
        let reachable = match result.reachable {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unknown",
        };
        let key_name = result
            .key_name
            .as_deref()
            .map(|name| format!(" key-ref={name}"))
            .unwrap_or_default();
        let key_source = result
            .key_source
            .map(|source| format!(" source={source}"))
            .unwrap_or_default();
        let http_status = result
            .http_status
            .map(|code| format!(" HTTP {code}"))
            .unwrap_or_default();
        let stream_status = if deep {
            format!(
                " stream={}",
                match result.stream_complete {
                    Some(true) => "complete",
                    Some(false) => "cut",
                    None => "unknown",
                }
            )
        } else {
            String::new()
        };
        println!(
            "- {}{}: {} reachable={} key={}{}{}{}{} ({})",
            result.provider_id,
            target,
            status,
            reachable,
            key_accepted,
            key_name,
            key_source,
            http_status,
            stream_status,
            result.detail
        );
    }

    Ok(())
}

fn opencode_config_candidates() -> Result<Vec<PathBuf>, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| "could not determine the user home directory".to_string())?;
    let config_dir = home.join(".config").join("opencode");

    Ok(vec![
        config_dir.join("opencode.json"),
        config_dir.join("opencode.jsonc"),
    ])
}

fn run_detect_target(target: &str) -> Result<(), String> {
    match target {
        "opencode" => {
            let candidates = opencode_config_candidates()?;
            let found = candidates
                .iter()
                .filter(|path| path.exists())
                .collect::<Vec<_>>();

            println!("target: {target}");

            if found.is_empty() {
                println!("config not found");
                println!("checked:");
                for path in candidates {
                    println!("- {}", path.display());
                }
            } else {
                for path in found {
                    println!("config found: {}", path.display());
                }
            }

            Ok(())
        }
        "codex" => {
            let home = std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("USERPROFILE")
                        .or_else(|| std::env::var_os("HOME"))
                        .map(PathBuf::from)
                        .map(|path| path.join(".codex"))
                })
                .ok_or_else(|| "could not determine the Codex home directory".to_string())?;
            let path = home.join("config.toml");
            println!("target: {target}");
            if path.exists() {
                println!("config found: {}", path.display());
            } else {
                println!("config not found");
                println!("checked:");
                println!("- {}", path.display());
            }
            Ok(())
        }
        _ => Err(format!("unsupported target: {target}")),
    }
}

fn run_doctor() {
    let report = llm_config_rs::doctor::discover();
    println!("doctor: read-only local configuration discovery");
    print_doctor_paths("manifest", &report.manifest_paths);
    println!("detected coding agents: {}", {
        if report.detected_targets.is_empty() {
            "none".to_string()
        } else {
            report.detected_targets.join(", ")
        }
    });
    for target in &report.detected_targets {
        print_doctor_paths(target, report.target_paths(target));
    }
    println!(
        "keys directory: {}",
        report
            .keys_dir
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "not found".to_string())
    );
    println!(
        "DSH_HOME: {}",
        report
            .dsh_home
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "not set".to_string())
    );
    println!("secret values are never displayed");
}

fn print_doctor_paths(label: &str, paths: &[PathBuf]) {
    if paths.is_empty() {
        println!("{label}: not found");
        return;
    }
    println!("{label}:");
    for path in paths {
        println!("- {}", path.display());
    }
}

fn custom_adapter(
    target: &str,
    adapter_path: Option<&str>,
) -> Result<llm_config_rs::custom::ExternalAdapter, String> {
    let adapter_path = adapter_path
        .ok_or_else(|| format!("custom target '{target}' requires --adapter <program>"))?;
    llm_config_rs::custom::ExternalAdapter::new(target, PathBuf::from(adapter_path))
}

fn run_plan(
    target: &str,
    adapter_path: Option<&str>,
    manifest_path: &str,
    config_path: &str,
) -> Result<(), String> {
    let manifest = load_manifest(manifest_path)?;

    let changes = match target {
        "opencode" => {
            validate_manifest(&manifest)?;
            let current = read_providers(Path::new(config_path))
                .map_err(|error| format!("failed to read OpenCode config: {error}"))?;
            build_plan(&manifest, &current)?
        }
        "dsh" => {
            validate_manifest(&manifest)?;
            let state = llm_config_rs::dsh::read(Path::new(config_path))
                .map_err(|error| format!("failed to read dsh config: {error}"))?;
            build_dsh_plan(&manifest, &state)?
        }
        "codex" => {
            validate_manifest(&manifest)?;
            let state = llm_config_rs::codex::read(Path::new(config_path))
                .map_err(|error| format!("failed to read Codex config: {error}"))?;
            build_codex_plan(&manifest, &state)?
        }
        _ => {
            let adapter = custom_adapter(target, adapter_path)?;
            let state = adapter.read(Path::new(config_path))?;
            adapter.build_plan(&manifest, &state)?.0
        }
    };

    print_plan(&changes);
    Ok(())
}

fn run_command(command: Command) -> Result<(), String> {
    match command {
        Command::Help => {
            println!("{}", usage());
            Ok(())
        }
        Command::Validate { path } => {
            let manifest = load_manifest(&path)?;
            run_validate(&manifest)
        }
        Command::List { path } => {
            let manifest = load_manifest(&path)?;
            run_list(&manifest);
            Ok(())
        }
        Command::Show { path, provider_id } => {
            let manifest = load_manifest(&path)?;
            run_show(&manifest, &provider_id)
        }
        Command::DetectPath { path } => {
            run_detect(&path);
            Ok(())
        }
        Command::DetectTarget { target } => run_detect_target(&target),
        Command::Doctor => {
            run_doctor();
            Ok(())
        }
        Command::Plan {
            target,
            adapter_path,
            manifest_path,
            config_path,
        } => run_plan(
            &target,
            adapter_path.as_deref(),
            &manifest_path,
            &config_path,
        ),
        Command::Apply {
            target,
            adapter_path,
            manifest_path,
            config_path,
            backup_path,
            prepared_path,
        } => run_apply(
            &target,
            adapter_path.as_deref(),
            &manifest_path,
            &config_path,
            &backup_path,
            &prepared_path,
        ),
        Command::Restore {
            target,
            backup_path,
            config_path,
        } => run_restore(&target, &backup_path, &config_path),
        Command::SecretsCheck { manifest_path } => run_secrets_check(&manifest_path),
        Command::Probe {
            target,
            manifest_path,
            deep,
        } => run_probe(target.as_deref(), &manifest_path, deep),
        Command::Gui { manifest_path } => run_gui(manifest_path),
    }
}

fn run_gui(manifest_path: String) -> Result<(), String> {
    #[cfg(feature = "gui")]
    {
        return llm_config_rs::gui::run(manifest_path);
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = manifest_path;
        Err("GUI support is disabled; rebuild with --features gui".to_string())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = parse_args(&args).and_then(run_command);

    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, parse_args};

    #[test]
    fn no_arguments_start_gui() {
        let args = vec!["llm-config-rs".to_string()];
        assert!(matches!(
            parse_args(&args),
            Ok(Command::Gui { manifest_path }) if manifest_path.is_empty()
        ));
    }
}
