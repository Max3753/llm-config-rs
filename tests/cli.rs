use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_llm-config-rs"))
        .args(args)
        .output()
        .expect("failed to run llm-config-rs")
}

fn run_cli_with_home(args: &[&str], home: &PathBuf) -> Output {
    Command::new(env!("CARGO_BIN_EXE_llm-config-rs"))
        .args(args)
        .env("USERPROFILE", home)
        .env("HOME", home)
        .output()
        .expect("failed to run llm-config-rs")
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    let mut request = Vec::new();
    let mut buffer = [0_u8; 512];
    let mut expected_length = None;
    loop {
        let count = stream
            .read(&mut buffer)
            .expect("HTTP request should be readable");
        if count == 0 {
            break;
        }
        request.extend_from_slice(&buffer[..count]);
        if expected_length.is_none()
            && let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n")
        {
            let header_end = header_end + 4;
            let headers = String::from_utf8_lossy(&request[..header_end]);
            let content_length = headers.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            });
            expected_length = Some(header_end + content_length.unwrap_or_default());
        }
        if expected_length.is_some_and(|length| request.len() >= length) {
            break;
        }
    }
    String::from_utf8(request).expect("placeholder test request should be UTF-8")
}

fn temporary_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "llm-config-rs-{}-{}-{}",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    ));

    std::fs::create_dir_all(&home).expect("failed to create temporary home");
    home
}

fn run_manifest_command(command: &str, fixture_name: &str) -> Output {
    let path = fixture_path(fixture_name);
    let path = path.to_str().expect("fixture path is not valid UTF-8");

    run_cli(&[command, path])
}

#[test]
fn validate_valid_manifest_succeeds() {
    let output = run_manifest_command("validate", "minimal.yaml");
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("manifest is valid"));
    assert!(stdout.contains("providers: 1"));
}

#[test]
fn secrets_check_reports_names_without_secret_values() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let directory = std::env::temp_dir().join(format!("llm-config-rs-cli-secrets-{suffix}"));
    std::fs::create_dir_all(&directory).expect("temporary directory should be created");
    let manifest_path = directory.join("manifest.yaml");
    let secrets_path = directory.join("secrets.env");
    std::fs::write(
        &manifest_path,
        r#"
version: 1
providers:
  test-provider:
    key: file:TEST_CLI_API_KEY
    targets:
      - opencode
    api: openai-completions
    baseURL: https://api.example.invalid
    models:
      - id: test-model
        name: Test Model
"#,
    )
    .expect("manifest should be written");
    std::fs::write(&secrets_path, "TEST_CLI_API_KEY=PLACEHOLDER_TEST_VALUE\n")
        .expect("secrets file should be written");

    let output = run_cli(&[
        "secrets",
        "check",
        manifest_path
            .to_str()
            .expect("manifest path should be valid"),
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("TEST_CLI_API_KEY"));
    assert!(stdout.contains("secrets.env=filled"));
    assert!(!stdout.contains("PLACEHOLDER_TEST_VALUE"));

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn probe_cli_reports_https_connection_failure_without_echoing_key() {
    let directory = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-probe-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).expect("temporary directory should be created");
    let manifest_path = directory.join("manifest.yaml");
    let home = temporary_home("probe");
    let keys_dir = home.join(".llmcfg").join("keys");
    std::fs::create_dir_all(&keys_dir).expect("temporary key directory should be created");
    std::fs::write(
        keys_dir.join("PLACEHOLDER_PROBE_KEY"),
        "PLACEHOLDER_PROBE_VALUE",
    )
    .expect("placeholder key should be written");
    std::fs::write(
        &manifest_path,
        r#"
version: 1
providers:
  probe-provider:
    key: file:PLACEHOLDER_PROBE_KEY
    targets:
      - opencode
    api: openai-completions
    baseURL: https://127.0.0.1:1/v1
    models:
      - id: placeholder-model
        name: Placeholder Model
"#,
    )
    .expect("manifest should be written");

    let output = run_cli_with_home(
        &[
            "probe",
            manifest_path
                .to_str()
                .expect("manifest path should be valid"),
        ],
        &home,
    );
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("probe-provider target=opencode"));
    assert!(stdout.contains("unreachable"));
    assert!(stdout.contains("key-ref=PLACEHOLDER_PROBE_KEY"));
    assert!(!stdout.contains("PLACEHOLDER_PROBE_VALUE"));

    let _ = std::fs::remove_dir_all(directory);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn probe_cli_sends_placeholder_auth_and_reports_acceptance_without_echoing_it() {
    let directory = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-probe-auth-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).expect("temporary directory should be created");
    let home = temporary_home("probe-auth");
    let keys_dir = home.join(".llmcfg").join("keys");
    std::fs::create_dir_all(&keys_dir).expect("temporary key directory should be created");
    std::fs::write(
        keys_dir.join("TEST_CLI_PROBE_KEY"),
        "PLACEHOLDER_CLI_PROBE_VALUE",
    )
    .expect("placeholder key should be written");

    let listener = TcpListener::bind("127.0.0.1:0").expect("local listener should bind");
    let port = listener
        .local_addr()
        .expect("listener address should be available")
        .port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("probe should connect");
        let mut request = Vec::new();
        let mut buffer = [0_u8; 256];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let count = stream.read(&mut buffer).expect("request should be read");
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
        }
        let request = String::from_utf8(request).expect("request headers should be UTF-8");
        assert!(request.starts_with("GET /v1/models HTTP/1.1\r\n"));
        assert!(request.contains("Authorization: Bearer PLACEHOLDER_CLI_PROBE_VALUE\r\n"));

        let body = br#"{"data":[{"id":"placeholder-model"}]}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .expect("response headers should be written");
        stream
            .write_all(body)
            .expect("response body should be written");
    });

    let manifest_path = directory.join("manifest.yaml");
    std::fs::write(
        &manifest_path,
        format!(
            r#"
version: 1
providers:
  probe-provider:
    key: file:TEST_CLI_PROBE_KEY
    targets: [opencode]
    api: openai-completions
    baseURL: http://127.0.0.1:{port}/v1
    models:
      - id: placeholder-model
        name: Placeholder Model
"#
        ),
    )
    .expect("manifest should be written");

    let output = run_cli_with_home(
        &[
            "probe",
            manifest_path
                .to_str()
                .expect("manifest path should be valid"),
        ],
        &home,
    );
    server.join().expect("local server should finish");
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("key=accepted"));
    assert!(stdout.contains("key-ref=TEST_CLI_PROBE_KEY"));
    assert!(stdout.contains("source=key file"));
    assert!(!stdout.contains("PLACEHOLDER_CLI_PROBE_VALUE"));

    let _ = std::fs::remove_dir_all(directory);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn probe_deep_cli_reports_complete_stream_without_echoing_key() {
    let directory = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-probe-deep-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).expect("temporary directory should be created");
    let home = temporary_home("probe-deep");
    let keys_dir = home.join(".llmcfg").join("keys");
    std::fs::create_dir_all(&keys_dir).expect("temporary key directory should be created");
    std::fs::write(
        keys_dir.join("TEST_DEEP_PROBE_KEY"),
        "PLACEHOLDER_DEEP_PROBE_VALUE",
    )
    .expect("placeholder key should be written");

    let listener = TcpListener::bind("127.0.0.1:0").expect("local listener should bind");
    let port = listener
        .local_addr()
        .expect("listener address should be available")
        .port();
    let server = std::thread::spawn(move || {
        let (mut models_stream, _) = listener.accept().expect("models probe should connect");
        let models_request = read_http_request(&mut models_stream);
        assert!(models_request.starts_with("GET /v1/models HTTP/1.1\r\n"));
        let models_body = br#"{"data":[{"id":"placeholder-model"}]}"#;
        write!(
            models_stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            models_body.len()
        )
        .expect("models response headers should be written");
        models_stream
            .write_all(models_body)
            .expect("models response body should be written");
        drop(models_stream);

        let (mut stream, _) = listener.accept().expect("stream probe should connect");
        let request = read_http_request(&mut stream);
        assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"));
        assert!(request.contains("Authorization: Bearer PLACEHOLDER_DEEP_PROBE_VALUE\r\n"));
        assert!(request.contains("\"stream\":true"));
        let body = b"data: {\"choices\":[]}\n\ndata: [DONE]\n\n";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .expect("stream response headers should be written");
        stream
            .write_all(body)
            .expect("stream response body should be written");
    });

    let manifest_path = directory.join("manifest.yaml");
    std::fs::write(
        &manifest_path,
        format!(
            r#"
version: 1
providers:
  probe-provider:
    key: file:TEST_DEEP_PROBE_KEY
    targets: [opencode]
    api: openai-completions
    baseURL: http://127.0.0.1:{port}/v1
    models:
      - id: placeholder-model
        name: Placeholder Model
"#
        ),
    )
    .expect("manifest should be written");

    let output = run_cli_with_home(
        &[
            "probe",
            "--deep",
            manifest_path
                .to_str()
                .expect("manifest path should be valid"),
        ],
        &home,
    );
    server.join().expect("local server should finish");
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("stream=complete"));
    assert!(stdout.contains("key=accepted"));
    assert!(!stdout.contains("PLACEHOLDER_DEEP_PROBE_VALUE"));

    let _ = std::fs::remove_dir_all(directory);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn validate_invalid_manifest_fails() {
    let output = run_manifest_command("validate", "invalid.yaml");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("manifest is invalid"));
    assert!(stderr.contains("must use env:NAME or file:NAME"));
}

#[test]
/// 测试列出清单文件的功能是否正常工作
/// 这个测试验证了运行清单列表命令后是否能正确显示预期的内容
fn list_manifest_succeeds() {
    // 运行清单命令，参数为"list"和"minimal.yaml"
    let output = run_manifest_command("list", "minimal.yaml");
    // 将命令的标准输出从字节数组转换为字符串，忽略无效的UTF-8序列
    let stdout = String::from_utf8_lossy(&output.stdout);

    // 断言命令执行成功，退出状态码为0
    assert!(output.status.success());
    // 断言标准输出中包含"test-provider"
    assert!(stdout.contains("test-provider"));
    // 断言标准输出中包含"test-model"
    assert!(stdout.contains("test-model"));
}

#[test]
fn show_existing_provider_succeeds() {
    let path = fixture_path("minimal.yaml");
    let path = path.to_str().expect("fixture path is not valid UTF-8");
    let output = run_cli(&["show", path, "test-provider"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("provider: test-provider"));
    assert!(stdout.contains("test-model"));
    assert!(stdout.contains("file:TEST_API_KEY"));
}

#[test]
fn show_missing_provider_fails() {
    let path = fixture_path("minimal.yaml");
    let path = path.to_str().expect("fixture path is not valid UTF-8");
    let output = run_cli(&["show", path, "missing-provider"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("provider not found: missing-provider"));
}

#[test]
fn validate_missing_file_fails() {
    let output = run_manifest_command("validate", "missing.yaml");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("failed to read manifest"));
}

#[test]
fn no_arguments_print_usage() {
    let output = run_cli(&[]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
}

#[test]
fn validate_missing_path_prints_usage() {
    let output = run_cli(&["validate"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
}

#[test]
fn show_missing_provider_id_prints_usage() {
    let path = fixture_path("minimal.yaml");
    let path = path.to_str().expect("fixture path is not valid UTF-8");
    let output = run_cli(&["show", path]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
}

#[test]
fn unknown_command_prints_error_and_usage() {
    let output = run_cli(&["unknown"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("unknown command: unknown"));
    assert!(stderr.contains("usage:"));
}

#[test]
fn detect_existing_config_succeeds() {
    let path = fixture_path("minimal.yaml");
    let path = path.to_str().expect("fixture path is not valid UTF-8");
    let output = run_cli(&["detect", path]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("config found:"));
    assert!(stdout.contains("minimal.yaml"));
}

#[test]
fn detect_missing_config_succeeds() {
    let path = fixture_path("missing.yaml");
    let path = path.to_str().expect("fixture path is not valid UTF-8");
    let output = run_cli(&["detect", path]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("config not found:"));
    assert!(stdout.contains("missing.yaml"));
}

#[test]
fn detect_missing_path_prints_usage() {
    let output = run_cli(&["detect"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
}

#[test]
fn detect_opencode_finds_config_in_user_home() {
    let home = temporary_home("found");
    let config_dir = home.join(".config").join("opencode");
    std::fs::create_dir_all(&config_dir).expect("failed to create config directory");
    std::fs::write(config_dir.join("opencode.json"), "{}").expect("failed to create config");

    let output = run_cli_with_home(&["detect", "--target", "opencode"], &home);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("target: opencode"));
    assert!(stdout.contains("config found:"));
    assert!(stdout.contains("opencode.json"));

    std::fs::remove_dir_all(home).expect("failed to remove temporary home");
}

#[test]
fn detect_opencode_reports_missing_config() {
    let home = temporary_home("missing");

    let output = run_cli_with_home(&["detect", "--target", "opencode"], &home);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("target: opencode"));
    assert!(stdout.contains("config not found"));
    assert!(stdout.contains("checked:"));
    assert!(stdout.contains("opencode.json"));
    assert!(stdout.contains("opencode.jsonc"));

    std::fs::remove_dir_all(home).expect("failed to remove temporary home");
}

#[test]
fn detect_unknown_target_fails() {
    let output = run_cli(&["detect", "--target", "unknown"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("unsupported target: unknown"));
}

#[test]
fn detect_target_without_name_prints_usage() {
    let output = run_cli(&["detect", "--target"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
    assert!(stderr.contains("detect --target <target>"));
}

#[test]
fn doctor_reports_local_configuration_locations_without_secret_values() {
    let output = run_cli(&["doctor"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("doctor: read-only local configuration discovery"));
    assert!(stdout.contains("keys directory:"));
    assert!(stdout.contains("secret values are never displayed"));
}

#[test]
fn long_help_succeeds() {
    let output = run_cli(&["--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("usage:"));
}

#[test]
fn help_command_succeeds() {
    let output = run_cli(&["help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("usage:"));
}

#[test]
fn plan_manifest_succeeds() {
    let manifest_path = fixture_path("minimal.yaml");
    let config_path = fixture_path("test.json");

    let manifest_path = manifest_path.to_str().expect("valid manifest path");
    let config_path = config_path.to_str().expect("valid config path");

    let output = run_cli(&["plan", manifest_path, config_path]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("plan:"));
    assert!(stdout.contains("test-provider: add"));
}

#[test]
fn plan_dsh_reports_missing_provider_as_add() {
    let manifest_path = fixture_path("dsh-only.yaml");
    let config_path = fixture_path("dsh-profile.yaml");
    let manifest_path = manifest_path.to_str().expect("valid manifest path");
    let config_path = config_path.to_str().expect("valid dsh config path");

    let output = run_cli(&["plan", "--target", "dsh", manifest_path, config_path]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("plan:"));
    assert!(stdout.contains("dsh-provider: add"));
}

#[test]
fn plan_codex_reports_missing_provider_as_add() {
    let manifest_path = fixture_path("codex-only.yaml");
    let config_path = fixture_path("codex-profile.toml");
    let output = run_cli(&[
        "plan",
        "--target",
        "codex",
        manifest_path.to_str().expect("valid manifest path"),
        config_path.to_str().expect("valid Codex config path"),
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("relay: add"));
}

#[test]
fn custom_target_protocol_supports_plan_and_apply() {
    let adapter = fixture_path("custom-json-adapter.cmd");
    let manifest = fixture_path("custom-only.yaml");
    let source_path = std::env::temp_dir().join(format!(
        "llm-config-rs-custom-source-{}.json",
        std::process::id()
    ));
    let backup_path = std::env::temp_dir().join(format!(
        "llm-config-rs-custom-backup-{}.json",
        std::process::id()
    ));
    let prepared_path = std::env::temp_dir().join(format!(
        "llm-config-rs-custom-prepared-{}.json",
        std::process::id()
    ));
    std::fs::write(&source_path, "{}\n").expect("custom source should be created");

    let plan = run_cli(&[
        "plan",
        "--target",
        "myagent",
        "--adapter",
        adapter.to_str().expect("adapter path should be valid"),
        manifest.to_str().expect("manifest path should be valid"),
        source_path.to_str().expect("source path should be valid"),
    ]);
    let plan_stdout = String::from_utf8_lossy(&plan.stdout);
    assert!(plan.status.success());
    assert!(plan_stdout.contains("relay: add"));

    let apply = run_cli(&[
        "apply",
        "--yes",
        "--target",
        "myagent",
        "--adapter",
        adapter.to_str().expect("adapter path should be valid"),
        manifest.to_str().expect("manifest path should be valid"),
        source_path.to_str().expect("source path should be valid"),
        backup_path.to_str().expect("backup path should be valid"),
        prepared_path
            .to_str()
            .expect("prepared path should be valid"),
    ]);
    let apply_stdout = String::from_utf8_lossy(&apply.stdout);
    let updated = std::fs::read_to_string(&source_path).expect("custom output should be readable");
    assert!(apply.status.success());
    assert!(apply_stdout.contains("apply complete"));
    assert!(updated.contains("providers:"));
    assert!(updated.contains("https://custom.example/v1"));

    let _ = std::fs::remove_file(source_path);
    let _ = std::fs::remove_file(backup_path);
    let _ = std::fs::remove_file(prepared_path);
}

#[test]
fn apply_codex_with_confirmation_preserves_user_tables_and_writes_profiles() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let source_path =
        std::env::temp_dir().join(format!("llm-config-rs-codex-source-{suffix}.toml"));
    let backup_path =
        std::env::temp_dir().join(format!("llm-config-rs-codex-backup-{suffix}.toml"));
    let prepared_path =
        std::env::temp_dir().join(format!("llm-config-rs-codex-prepared-{suffix}.toml"));
    std::fs::copy(fixture_path("codex-profile.toml"), &source_path)
        .expect("temporary Codex source should be created");
    let original = std::fs::read(&source_path).expect("source should be readable");

    let output = run_cli(&[
        "apply",
        "--yes",
        "--target",
        "codex",
        fixture_path("codex-only.yaml")
            .to_str()
            .expect("valid manifest path"),
        source_path.to_str().expect("valid source path"),
        backup_path.to_str().expect("valid backup path"),
        prepared_path.to_str().expect("valid prepared path"),
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let updated = std::fs::read_to_string(&source_path).expect("updated Codex source should read");

    assert!(output.status.success());
    assert!(stdout.contains("relay: add"));
    assert!(stdout.contains("apply complete"));
    assert!(updated.contains("model = \"gpt-5.5\""));
    assert!(updated.contains("[model_providers.openai]"));
    assert!(updated.contains("[model_providers.relay]"));
    assert!(updated.contains("[profiles.relay-relay-one]"));
    assert!(updated.contains("[profiles.relay-relay-two]"));
    assert_eq!(
        std::fs::read(&backup_path).expect("backup should read"),
        original
    );

    let _ = std::fs::remove_file(source_path);
    let _ = std::fs::remove_file(backup_path);
    let _ = std::fs::remove_file(prepared_path);
}

#[test]
fn plan_custom_target_requires_an_adapter_program() {
    let output = run_cli(&[
        "plan",
        "--target",
        "unknown",
        fixture_path("minimal.yaml").to_str().expect("valid path"),
        fixture_path("test.json").to_str().expect("valid path"),
    ]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("custom target 'unknown' requires --adapter <program>"));
}

#[test]
fn plan_missing_path_prints_usage() {
    let output = run_cli(&["plan"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
}

#[test]
fn plan_with_no_changes_reports_no_changes() {
    let manifest_path = fixture_path("dsh-only.yaml");
    let config_path = fixture_path("test.json");

    let manifest_path = manifest_path.to_str().expect("valid manifest path");
    let config_path = config_path.to_str().expect("valid config path");

    let output = run_cli(&["plan", manifest_path, config_path]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("plan:"));
    assert!(stdout.contains("no changes"));
}

#[test]
fn plan_with_matching_provider_reports_unchanged() {
    let manifest_path = fixture_path("minimal.yaml");
    let config_path = fixture_path("opencode-matching.json");

    let manifest_path = manifest_path.to_str().expect("valid manifest path");
    let config_path = config_path.to_str().expect("valid config path");

    let output = run_cli(&["plan", manifest_path, config_path]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("test-provider: unchanged"));
}

#[test]
fn plan_with_different_provider_reports_update() {
    let manifest_path = fixture_path("minimal.yaml");
    let config_path = fixture_path("opencode-different.json");

    let manifest_path = manifest_path.to_str().expect("valid manifest path");
    let config_path = config_path.to_str().expect("valid config path");

    let output = run_cli(&["plan", manifest_path, config_path]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("test-provider: update"));
}

#[test]
fn apply_without_confirmation_prints_usage() {
    let output = run_cli(&[
        "apply",
        fixture_path("minimal.yaml").to_str().expect("valid path"),
        fixture_path("test.json").to_str().expect("valid path"),
        "backup.json",
        "prepared.json",
    ]);

    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
    assert!(stderr.contains("apply --yes"));
}

#[test]
fn apply_with_confirmation_updates_temporary_config() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let source_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-apply-source-{suffix}.json"));
    let backup_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-apply-backup-{suffix}.json"));
    let prepared_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-apply-prepared-{suffix}.json"));
    let fixture = fixture_path("test.json");
    let manifest = fixture_path("minimal.yaml");

    std::fs::copy(&fixture, &source_path).expect("temporary source should be created");
    let original = std::fs::read_to_string(&source_path).expect("source should be readable");
    let manifest = manifest
        .to_str()
        .expect("manifest path should be valid UTF-8");
    let source = source_path
        .to_str()
        .expect("source path should be valid UTF-8");
    let backup = backup_path
        .to_str()
        .expect("backup path should be valid UTF-8");
    let prepared = prepared_path
        .to_str()
        .expect("prepared path should be valid UTF-8");

    let output = run_cli(&["apply", "--yes", manifest, source, backup, prepared]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("apply complete"));

    let updated: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&source_path).expect("updated source should be readable"),
    )
    .expect("updated source should contain valid JSON");
    let backup_contents = std::fs::read_to_string(&backup_path).expect("backup should be readable");

    assert!(updated["provider"]["test-provider"].is_object());
    assert_eq!(backup_contents, original);
    assert!(prepared_path.exists());

    assert!(stdout.contains("plan:"));
    assert!(stdout.contains("test-provider: add"));
    assert!(stdout.contains("apply complete"));

    let _ = std::fs::remove_file(&source_path);
    let _ = std::fs::remove_file(&backup_path);
    let _ = std::fs::remove_file(&prepared_path);
}

#[test]
fn apply_dsh_with_confirmation_updates_temporary_config() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let source_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-dsh-source-{suffix}.yaml"));
    let backup_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-dsh-backup-{suffix}.yaml"));
    let prepared_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-dsh-prepared-{suffix}.yaml"));
    std::fs::copy(fixture_path("dsh-profile.yaml"), &source_path)
        .expect("temporary dsh source should be created");
    let original = std::fs::read(&source_path).expect("source should be readable");
    let manifest = fixture_path("dsh-only.yaml");
    let output = run_cli(&[
        "apply",
        "--yes",
        "--target",
        "dsh",
        manifest.to_str().expect("valid manifest path"),
        source_path.to_str().expect("valid source path"),
        backup_path.to_str().expect("valid backup path"),
        prepared_path.to_str().expect("valid prepared path"),
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let updated = std::fs::read_to_string(&source_path).expect("updated source should read");

    assert!(output.status.success());
    assert!(stdout.contains("dsh-provider: add"));
    assert!(stdout.contains("apply complete"));
    assert!(updated.contains("dsh-provider:"));
    assert!(updated.contains("apiKeyEnv: TEST_API_KEY"));
    assert_eq!(
        std::fs::read(&backup_path).expect("backup should read"),
        original
    );

    let _ = std::fs::remove_file(source_path);
    let _ = std::fs::remove_file(backup_path);
    let _ = std::fs::remove_file(prepared_path);
}

#[test]
fn restore_dsh_with_confirmation_updates_temporary_config() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let backup_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-dsh-restore-backup-{suffix}.yaml"
    ));
    let target_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-dsh-restore-target-{suffix}.yaml"
    ));
    std::fs::copy(fixture_path("dsh-profile.yaml"), &backup_path)
        .expect("temporary dsh backup should be created");
    std::fs::write(
        &target_path,
        "- id: llm-pi-ai\n  config:\n    providers: {}\n",
    )
    .expect("temporary dsh target should be created");

    let output = run_cli(&[
        "restore",
        "--yes",
        "--target",
        "dsh",
        backup_path.to_str().expect("valid backup path"),
        target_path.to_str().expect("valid target path"),
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let restored = std::fs::read_to_string(&target_path).expect("restored target should read");

    assert!(output.status.success());
    assert!(stdout.contains("restore complete"));
    assert!(restored.contains("managed-provider:"));
    assert!(restored.contains("user-provider:"));

    let _ = std::fs::remove_file(backup_path);
    let _ = std::fs::remove_file(target_path);
}

#[test]
fn apply_with_existing_backup_replaces_backup_and_updates_source() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let source_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-apply-existing-source-{suffix}.json"
    ));
    let backup_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-apply-existing-backup-{suffix}.json"
    ));
    let prepared_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-apply-existing-prepared-{suffix}.json"
    ));
    let fixture = fixture_path("test.json");
    let manifest = fixture_path("minimal.yaml");

    std::fs::copy(&fixture, &source_path).expect("temporary source should be created");
    let original = std::fs::read_to_string(&source_path).expect("source should be readable");
    std::fs::write(&backup_path, "existing backup").expect("existing backup should be written");

    let manifest = manifest
        .to_str()
        .expect("manifest path should be valid UTF-8");
    let source = source_path
        .to_str()
        .expect("source path should be valid UTF-8");
    let backup = backup_path
        .to_str()
        .expect("backup path should be valid UTF-8");
    let prepared = prepared_path
        .to_str()
        .expect("prepared path should be valid UTF-8");

    let output = run_cli(&["apply", "--yes", manifest, source, backup, prepared]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("apply complete"));
    assert_ne!(
        std::fs::read_to_string(&source_path).expect("updated source should remain readable"),
        original
    );
    assert_eq!(
        std::fs::read_to_string(&backup_path).expect("latest backup should be readable"),
        original
    );
    assert!(prepared_path.exists());

    let _ = std::fs::remove_file(&source_path);
    let _ = std::fs::remove_file(&backup_path);
    let _ = std::fs::remove_file(&prepared_path);
}

#[test]
fn apply_with_same_backup_and_prepared_path_fails_without_creating_files() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let source_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-colliding-apply-source-{suffix}.json"
    ));
    let shared_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-colliding-apply-output-{suffix}.json"
    ));
    let original_source = fixture_path("test.json");
    let manifest = fixture_path("minimal.yaml");

    std::fs::copy(&original_source, &source_path).expect("temporary source should be created");
    let original_contents = std::fs::read(&source_path).expect("source should be readable");

    let manifest_string = manifest
        .to_str()
        .expect("manifest path should be valid UTF-8");
    let source_string = source_path
        .to_str()
        .expect("source path should be valid UTF-8");
    let shared_string = shared_path
        .to_str()
        .expect("shared path should be valid UTF-8");

    let output = run_cli(&[
        "apply",
        "--yes",
        manifest_string,
        source_string,
        shared_string,
        shared_string,
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("source, backup, and prepared paths must be different"));
    assert!(!stdout.contains("apply complete"));
    assert_eq!(
        std::fs::read(&source_path).expect("source should remain readable"),
        original_contents
    );
    assert!(!shared_path.exists());

    let _ = std::fs::remove_file(&source_path);
    let _ = std::fs::remove_file(&shared_path);
}

#[test]
fn restore_without_confirmation_prints_usage() {
    let output = run_cli(&["restore", "backup.json", "target.json"]);

    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("usage:"));
    assert!(stderr.contains("restore --yes"));
}

#[test]
fn restore_with_confirmation_updates_temporary_config() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let backup_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-restore-backup-{suffix}.json"));
    let target_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-restore-target-{suffix}.json"));
    let backup = serde_json::json!({
        "provider": {
            "original-provider": {
                "name": "Original"
            }
        },
        "theme": "dark"
    });
    let changed = serde_json::json!({
        "provider": {
            "changed-provider": {
                "name": "Changed"
            }
        },
        "theme": "light"
    });

    std::fs::write(
        &backup_path,
        serde_json::to_string_pretty(&backup).expect("backup should serialize"),
    )
    .expect("backup should be written");
    std::fs::write(
        &target_path,
        serde_json::to_string_pretty(&changed).expect("target should serialize"),
    )
    .expect("target should be written");

    let backup_path_string = backup_path
        .to_str()
        .expect("backup path should be valid UTF-8");
    let target_path_string = target_path
        .to_str()
        .expect("target path should be valid UTF-8");
    let output = run_cli(&["restore", "--yes", backup_path_string, target_path_string]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("restore complete"));

    let restored: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&target_path).expect("restored target should be readable"),
    )
    .expect("restored target should contain valid JSON");

    assert_eq!(restored, backup);
    assert!(backup_path.exists());

    let _ = std::fs::remove_file(&backup_path);
    let _ = std::fs::remove_file(&target_path);
}

#[test]
fn restore_with_missing_backup_fails_without_changing_target() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let backup_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-missing-restore-backup-{suffix}.json"
    ));
    let target_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-missing-restore-target-{suffix}.json"
    ));
    let target = serde_json::json!({
        "theme": "unchanged"
    });

    std::fs::write(
        &target_path,
        serde_json::to_string_pretty(&target).expect("target should serialize"),
    )
    .expect("target should be written");

    let backup_path_string = backup_path
        .to_str()
        .expect("backup path should be valid UTF-8");
    let target_path_string = target_path
        .to_str()
        .expect("target path should be valid UTF-8");
    let output = run_cli(&["restore", "--yes", backup_path_string, target_path_string]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(!stderr.is_empty());

    let current: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&target_path).expect("target should remain readable"),
    )
    .expect("target should still contain valid JSON");

    assert_eq!(current, target);
    assert!(!backup_path.exists());

    let _ = std::fs::remove_file(&backup_path);
    let _ = std::fs::remove_file(&target_path);
}

#[test]
fn restore_with_invalid_backup_fails_without_changing_target() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let backup_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-invalid-restore-backup-{suffix}.json"
    ));
    let target_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-invalid-restore-target-{suffix}.json"
    ));
    let target = serde_json::json!({
        "provider": {
            "unchanged-provider": {
                "name": "Unchanged"
            }
        }
    });
    let invalid_backups = ["{invalid json}", "[]"];

    std::fs::write(
        &target_path,
        serde_json::to_string_pretty(&target).expect("target should serialize"),
    )
    .expect("target should be written");
    let original_target = std::fs::read(&target_path).expect("target should be readable");

    let backup_path_string = backup_path
        .to_str()
        .expect("backup path should be valid UTF-8");
    let target_path_string = target_path
        .to_str()
        .expect("target path should be valid UTF-8");

    for invalid_backup in invalid_backups {
        std::fs::write(&backup_path, invalid_backup).expect("invalid backup should be written");
        let original_backup = std::fs::read(&backup_path).expect("backup should be readable");

        let output = run_cli(&["restore", "--yes", backup_path_string, target_path_string]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        assert!(!output.status.success());
        assert!(stderr.contains("backup config is invalid"));
        assert!(!stdout.contains("restore complete"));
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
fn restore_with_same_backup_and_target_path_fails_without_changing_file() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let config_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-same-restore-path-{suffix}.json"));
    let config = serde_json::json!({
        "provider": {
            "unchanged-provider": {
                "name": "Unchanged"
            }
        }
    });

    std::fs::write(
        &config_path,
        serde_json::to_string_pretty(&config).expect("config should serialize"),
    )
    .expect("config should be written");
    let original = std::fs::read(&config_path).expect("config should be readable");
    let config_path_string = config_path
        .to_str()
        .expect("config path should be valid UTF-8");

    let output = run_cli(&["restore", "--yes", config_path_string, config_path_string]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("backup and target paths must be different"));
    assert!(!stdout.contains("restore complete"));
    assert_eq!(
        std::fs::read(&config_path).expect("config should remain readable"),
        original
    );

    let _ = std::fs::remove_file(&config_path);
}

#[test]
fn restore_with_readonly_target_fails_without_changing_files() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );
    let backup_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-readonly-restore-backup-{suffix}.json"
    ));
    let target_path = std::env::temp_dir().join(format!(
        "llm-config-rs-cli-readonly-restore-target-{suffix}.json"
    ));
    let backup = serde_json::json!({
        "provider": {
            "original-provider": {
                "name": "Original"
            }
        }
    });
    let target = serde_json::json!({
        "provider": {
            "changed-provider": {
                "name": "Changed"
            }
        }
    });

    std::fs::write(
        &backup_path,
        serde_json::to_string_pretty(&backup).expect("backup should serialize"),
    )
    .expect("backup should be written");
    std::fs::write(
        &target_path,
        serde_json::to_string_pretty(&target).expect("target should serialize"),
    )
    .expect("target should be written");

    let original_backup = std::fs::read(&backup_path).expect("backup should be readable");
    let original_target = std::fs::read(&target_path).expect("target should be readable");

    let mut permissions = std::fs::metadata(&target_path)
        .expect("target metadata should be readable")
        .permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&target_path, permissions).expect("target should become readonly");

    let backup_path_string = backup_path
        .to_str()
        .expect("backup path should be valid UTF-8");
    let target_path_string = target_path
        .to_str()
        .expect("target path should be valid UTF-8");
    let output = run_cli(&["restore", "--yes", backup_path_string, target_path_string]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("target config is read-only"));
    assert!(!stdout.contains("restore complete"));
    assert_eq!(
        std::fs::read(&backup_path).expect("backup should remain readable"),
        original_backup
    );
    assert_eq!(
        std::fs::read(&target_path).expect("target should remain readable"),
        original_target
    );
    assert!(backup_path.exists());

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
fn apply_with_no_changes_reports_no_changes() {
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_nanos()
    );

    let source_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-noop-source-{suffix}.json"));
    let backup_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-noop-backup-{suffix}.json"));
    let prepared_path =
        std::env::temp_dir().join(format!("llm-config-rs-cli-noop-prepared-{suffix}.json"));

    let fixture = fixture_path("opencode-matching.json");
    let manifest = fixture_path("minimal.yaml");

    std::fs::copy(&fixture, &source_path).expect("temporary source should be created");

    let manifest = manifest
        .to_str()
        .expect("manifest path should be valid UTF-8");
    let source = source_path
        .to_str()
        .expect("source path should be valid UTF-8");
    let backup = backup_path
        .to_str()
        .expect("backup path should be valid UTF-8");
    let prepared = prepared_path
        .to_str()
        .expect("prepared path should be valid UTF-8");

    let output = run_cli(&["apply", "--yes", manifest, source, backup, prepared]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("no changes"));
    assert!(!stdout.contains("apply complete"));
    assert!(!backup_path.exists());
    assert!(!prepared_path.exists());

    assert!(stdout.contains("no changes"));
    assert!(!stdout.contains("apply complete"));

    let _ = std::fs::remove_file(&source_path);
    let _ = std::fs::remove_file(&backup_path);
    let _ = std::fs::remove_file(&prepared_path);
}
