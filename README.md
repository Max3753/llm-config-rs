# llm-config-rs

`llm-config-rs` 是一个本地 LLM 配置控制中心，提供 CLI 和 egui 桌面 GUI。它用一个受校验的 manifest 管理多个 Coding Agent 的 provider、模型、端点和密钥引用，并在写入前生成计划、创建备份和执行写后校验。

项目面向实际配置维护场景：统一 provider 信息、保留目标配置中的非托管字段、检查密钥来源、探测模型端点，并把可回滚的配置变更应用到 OpenCode、DSH 和 Codex。

## 能力概览

- manifest 的 YAML 读取、校验、列出和查询
- OpenCode、DSH、Codex 配置的读取、差异计划、应用和恢复
- 自定义 target 的外部进程适配器协议
- provider、模型、API 类型、endpoint 和 target 的统一管理
- `env:NAME` 与 `file:NAME` 两类密钥引用
- endpoint 可达性、模型列表和 API Key 接受状态探测
- GUI 中的 provider 编辑、模型获取、目标路由、计划预览和应用确认
- 从本机已发现的 OpenCode、DSH、Codex 配置生成 manifest 导入预览
- 写入前备份、原子替换、写后校验与失败回滚

## 快速开始

### CLI

验证示例 manifest：

```powershell
cargo run -- validate tests/fixtures/minimal.yaml
```

查看 provider：

```powershell
cargo run -- list tests/fixtures/minimal.yaml
cargo run -- show tests/fixtures/minimal.yaml test-provider
```

自动发现本机配置：

```powershell
cargo run -- doctor
cargo run -- detect --target opencode
```

启动 GUI：

```powershell
cargo run --features gui -- gui [manifest-path]
```

Windows 也可以运行仓库根目录的 `start.bat`。

发布压缩包中的 `llm-config-rs.exe` 可以直接双击启动 GUI；不提供命令行参数时会自动进入 GUI。需要使用 CLI 时，在终端中为它提供命令参数即可。

### GUI 工作流

```mermaid
flowchart LR
    A[发现本机配置] --> B[导入预览]
    B --> C[编辑 Provider 与模型]
    C --> D[写入 manifest]
    D --> E[生成目标计划]
    E --> F[确认并应用]
    F --> G[备份与写后校验]
```

GUI 启动后会显示检测到的目标和配置路径。首次使用时可以预览从现有配置导入的 provider；存在冲突或多 target 映射时，必须在界面中处理后才能生成 manifest。编辑器支持获取 `/models` 列表、逐项选择模型并加入草稿。

Provider 编辑内容先保存在内存中。写入 manifest 需要选择输出路径并明确确认；目标配置应用是独立的后续动作。应用前可以查看 OpenCode、DSH 或 Codex 的差异计划，确认后再写入。

### GUI 界面

首次启动且尚未加载 manifest 时，GUI 会进入工作区设置页面。它会只读扫描本机配置，展示发现的 Coding Agent 和 provider 导入预览；用户确认后才生成并加载 manifest。

![首次启动工作区设置：扫描本机工具并预览 provider 导入](docs/images/first-run-workspace.png)

加载 manifest 后，可以在 Providers 工作区统一查看 provider、模型、目标和实时检查状态，并继续编辑或生成目标配置计划。

![Provider 工作区：查看 provider、模型和目标状态](docs/images/provider-workspace.png)

## CLI 命令

| 命令 | 作用 |
| --- | --- |
| `validate <manifest>` | 校验 manifest |
| `list <manifest>` | 列出 provider |
| `show <manifest> <provider>` | 查看指定 provider |
| `detect <path>` | 检查指定路径 |
| `detect --target <target>` | 发现目标配置路径 |
| `doctor` | 汇总本机 manifest、目标配置和密钥目录 |
| `plan ...` | 只读生成差异计划 |
| `apply --yes ...` | 备份并应用配置 |
| `restore --yes ...` | 从托管备份恢复配置 |
| `secrets check <manifest>` | 检查密钥引用来源和状态 |
| `probe [--deep] <manifest>` | 探测 endpoint、模型列表和 API Key 状态 |
| `gui [manifest]` | 启动桌面 GUI，需要 `gui` feature |

### 计划、应用与恢复

OpenCode：

```powershell
cargo run -- plan tests/fixtures/minimal.yaml <opencode-config-path>
cargo run -- apply --yes tests/fixtures/minimal.yaml <opencode-config-path> <backup-path> <prepared-path>
cargo run -- restore --yes <backup-path> <opencode-config-path>
```

DSH：

```powershell
cargo run -- plan --target dsh tests/fixtures/dsh-only.yaml <dsh-config-path>
cargo run -- apply --yes --target dsh tests/fixtures/dsh-only.yaml <dsh-config-path> <backup-path> <prepared-path>
cargo run -- restore --yes --target dsh <backup-path> <dsh-config-path>
```

Codex：

```powershell
cargo run -- plan --target codex tests/fixtures/codex-only.yaml <codex-config-path>
cargo run -- apply --yes --target codex tests/fixtures/codex-only.yaml <codex-config-path> <backup-path> <prepared-path>
cargo run -- restore --yes --target codex <backup-path> <codex-config-path>
```

`apply` 必须显式提供 `--yes`、备份路径和 prepared 路径。托管备份可以复用并更新为最新回退点；prepared 路径必须不存在，避免使用旧的中间文件。命令成功后会打印备份和 prepared 文件路径。

## Manifest

manifest 只保存配置意图和密钥引用，不保存密钥值。一个 provider 可以针对不同 target 指定不同的密钥引用或 endpoint：

```yaml
version: 1
providers:
  shared-provider:
    key: env:DEFAULT_API_KEY
    keyByTarget:
      opencode: file:OPENAI_MAIN_API_KEY
      dsh: env:DSH_API_KEY
    targets: [opencode, dsh]
    api: openai-completions
    baseURL: https://api.example.invalid/v1
    baseURLByTarget:
      dsh: https://dsh.example.invalid/v1
    models:
      - id: example-model
        name: Example model
```

`key` 和 `baseURL` 是默认值；`keyByTarget.<target>` 和 `baseURLByTarget.<target>` 只覆盖对应 target。密钥引用必须是 `env:NAME` 或 `file:NAME` 格式。

同一 target 的一个 provider 只选择一个当前密钥引用。需要多个 DSH Key 时，应创建多个 provider 条目；OpenCode 的原生账户切换记录由 OpenCode 自己管理。

## 密钥与隐私

- manifest、计划、日志和界面状态只显示密钥引用名或脱敏状态。
- `env:NAME` 从进程环境读取；DSH 也支持自己的 `.env` 或 credentials 来源。
- `file:NAME` 默认读取用户目录下的 `.llmcfg/keys/NAME`。
- GUI 的 API Key 输入框会遮蔽内容，保存时写入本地密钥文件，manifest 仍只保存引用。
- 新建 provider 默认使用独立的 `<PROVIDER_ID>_API_KEY` 引用名，避免覆盖通用 `API_KEY`。
- 编辑已有 provider 时会保留原密钥引用；如果修改 ID 后仍使用通用 `API_KEY`，GUI 会提供切换到 provider 专属引用的按钮，旧密钥文件不会被自动覆盖。
- 已存在的密钥文件替换前需要再次确认。
- 缺少密钥时探测会跳过认证请求；HTTP `401`/`403` 或认证错误会标记为 rejected，成功返回模型列表才标记为 accepted。
- HTTPS 使用系统根证书和主机名校验，不因证书错误降级为明文。

检查密钥状态：

```powershell
cargo run -- secrets check tests/fixtures/minimal.yaml
```

探测 endpoint：

```powershell
cargo run -- probe tests/fixtures/minimal.yaml
cargo run -- probe --target opencode tests/fixtures/minimal.yaml
cargo run -- probe --deep tests/fixtures/minimal.yaml
```

`--deep` 会对每个 provider 的首个模型执行最小流式请求，并区分完整结束和中断响应。任何探测输出都不包含完整密钥值。

## 目标适配

### OpenCode

适配器按 provider 字段合并配置，只修改 manifest 管理的字段，保留非托管字段和账户信息。应用前会创建 `<target-file>.llm-config-rs.bak` 托管备份。

### DSH

适配器保留未知字段、注释和非托管字节，支持 plan、apply 和 restore。一个 DSH provider 配置块只有一个 `apiKeyEnv`；多个 Key 应使用多个 provider 条目表达。

### Codex

适配器写入 `model_providers` 和 `profiles`，保留非托管 TOML 表和顶层配置。当前支持 `openai-responses`，并拒绝 Codex 的保留 provider ID。

### 自定义 target

CLI 可以通过外部进程适配器接入其他工具：

```powershell
cargo run -- plan --target myagent --adapter <adapter-program> <manifest-path> <config-path>
cargo run -- apply --yes --target myagent --adapter <adapter-program> <manifest-path> <config-path> <backup-path> <prepared-path>
```

适配器通过 stdin/stdout 使用 `protocol: 1` 的 JSON 请求和响应，支持 `read`、`desired`、`render`、`verify` 操作。示例见 [tests/fixtures/custom-json-adapter.cmd](tests/fixtures/custom-json-adapter.cmd) 和 [tests/fixtures/custom-only.yaml](tests/fixtures/custom-only.yaml)。

## 写入安全

写入流程遵循以下顺序：

1. 读取当前配置并生成差异计划。
2. 创建或更新唯一的托管备份。
3. 生成 prepared 文件，并通过原子替换提交目标文件。
4. 重新读取并校验目标配置。
5. 校验失败时使用备份回滚。

`validate`、`detect`、`doctor`、`plan` 和普通 `probe` 不修改配置文件。只有显式确认的 `apply` 或 GUI 应用操作会写入目标配置。

## 文档与测试

- [GUI 验收用例](docs/gui-use-cases.md)
- [自定义 target 示例](tests/fixtures/custom-json-adapter.cmd)
- [示例 manifest](tests/fixtures/minimal.yaml)
- [贡献指南](CONTRIBUTING.md)
- [安全漏洞报告](SECURITY.md)
- [MIT 许可证](LICENSE)

本地检查：

```powershell
cargo fmt --check
cargo check --features gui
cargo test --features gui
git diff --check
```

项目中的测试 fixture 只使用示例 endpoint、引用名和占位密钥，不包含真实凭据。
