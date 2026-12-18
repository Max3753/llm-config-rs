# llm-config-rs

使用 Rust 重写 `llm-config` 的实验性项目，并在后续为它增加一个基础桌面界面。

这个项目主要用于学习 Rust，同时验证一个真实配置工具从 JavaScript 原型迁移到 Rust 的完整过程。项目会逐步实现配置读取、校验、差异计划、备份写入、回滚、密钥管理和 provider 探测等能力。

当前项目已完成 manifest 数据模型、YAML 读取与校验，并提供 CLI。当前 CLI 支持 `validate`、`list`、`show`、`detect`、只读本地配置发现 `doctor`、`plan`、带明确确认的 `apply` / `restore`、离线 `secrets check` 和 HTTP endpoint `probe`。OpenCode、dsh 与 Codex 配置适配、安全写入及恢复核心已完成。

## CLI 使用

验证 manifest：

```powershell
cargo run -- validate tests/fixtures/minimal.yaml
```

列出 provider：

```powershell
cargo run -- list tests/fixtures/minimal.yaml
```

显示指定 provider：

```powershell
cargo run -- show tests/fixtures/minimal.yaml test-provider
```

检查本地密钥引用来源（只输出引用名和状态，不输出密钥值）：

```powershell
cargo run -- secrets check <manifest-path>
```

探测 manifest 中各 target 的 `/models` endpoint，或只探测指定 target：

```powershell
cargo run -- probe <manifest-path>
cargo run -- probe --target opencode <manifest-path>
cargo run -- probe --deep <manifest-path>
cargo run -- probe --deep --target opencode <manifest-path>
```

探测支持经过证书校验的 `http://` 和 `https://`。HTTPS 默认使用系统内置的 Mozilla 根证书并校验服务器主机名；证书不受信任或主机名不匹配时请求失败，不会降级为明文。探测会从本地 key 文件、dsh credentials / `.env` 或当前进程环境只读解析引用值，再按 API 类型发送认证头；缺少密钥时跳过请求。输出只包含引用名和来源类别，不包含密钥值。

`key=accepted` 仅在 `/models` 返回非 HTML 的 JSON 模型数组时报告；`401` / `403` 或认证错误体报告 `rejected`；其他响应保持 `unknown`，避免把 HTTP 可达误判为密钥有效。

`probe --deep` 会使用 manifest 中每个 provider 的第一个模型发送最小流式请求。OpenAI Chat Completions 使用 `/chat/completions` 和 `[DONE]`，OpenAI Responses 使用 `/responses` 和 `response.completed`，Anthropic Messages 使用 `/messages` 和 `message_stop`。完整结束报告 `stream=complete`，2xx 但没有结束标记报告 `stream-cut`；非流式 JSON 响应也视为端到端可用。

检查指定路径是否存在：

```powershell
cargo run -- detect tests/fixtures/minimal.yaml
```

自动发现 OpenCode 配置：

```powershell
cargo run -- detect --target opencode
```

发现本机已有的 manifest、OpenCode、dsh、Codex 配置和密钥目录。此命令只读取路径和必要的结构标记，不输出密钥值，也不修改文件：

```powershell
cargo run -- doctor
```

计算 manifest 与 OpenCode 配置之间的差异：

```powershell
cargo run -- plan tests/fixtures/minimal.yaml tests/fixtures/test.json
# dsh 只读计划
cargo run -- plan --target dsh tests/fixtures/dsh-only.yaml tests/fixtures/dsh-profile.yaml
# Codex 只读计划
cargo run -- plan --target codex tests/fixtures/codex-only.yaml tests/fixtures/codex-profile.toml
```

查看帮助：

```powershell
cargo run -- --help
```

应用 manifest 到指定 OpenCode 配置：

```powershell
cargo run -- apply --yes tests/fixtures/minimal.yaml <opencode-config-path> <backup-path> <prepared-path>
```

`apply` 必须显式提供 `--yes`、备份路径和 prepared 路径。备份或 prepared 文件已存在时，命令会停止，不覆盖已有文件。

从备份恢复指定 OpenCode 配置：

```powershell
cargo run -- restore --yes <backup-path> <opencode-config-path>
```

应用 Codex manifest 时必须显式指定 `--target codex`、备份路径和 prepared 路径：

```powershell
cargo run -- apply --yes --target codex tests/fixtures/codex-only.yaml <codex-config-path> <backup-path> <prepared-path>
cargo run -- restore --yes --target codex <backup-path> <codex-config-path>
```

Codex 只支持 `openai-responses`。每个 provider 写入一个 `[model_providers.<id>]` 表，每个模型写入一个 `[profiles.*]` 块；单模型 profile 名为 provider id，多模型 profile 名为 `<provider>-<model>`。`openai`、`ollama` 和 `lmstudio` 是 Codex 内置保留 id，不能作为 manifest provider id。未指定 `--target codex` 且 manifest 没有 Codex provider 时，Codex 配置不会被读取或写入。

## 项目目标

- 使用 Rust 建立稳定、可测试的配置管理核心。
- 兼容现有 `llm-config` 的主要 manifest 语义。
- 管理多个 LLM 工具的 provider 配置。
- 保留非托管配置和原文件中的重要格式内容。
- 所有写入操作都经过计划、备份、校验和必要的回滚。
- 在不泄漏密钥的前提下检查 endpoint 可达性和 API key 接受情况。
- 让命令行界面和桌面界面共享同一套核心逻辑。

## 计划支持的目标工具

第一阶段计划支持：

- OpenCode
- DeepSeek Harness（dsh）
- Codex（可选启用）

后续可以通过扩展协议支持其他工具。

## 核心概念

项目以一份 manifest 作为配置意图来源：

```text
llm.config.yaml
        │
        ├── 校验 manifest
        ├── 读取目标工具的当前配置
        ├── 生成差异计划
        ├── 备份并写入
        └── 写后校验，失败时回滚
```

manifest 只描述需要托管的 provider、模型、API 类型、endpoint、target 和密钥引用。目标工具原生配置中的非托管内容应当保持不变。

## 计划中的功能

### 离线功能

- `detect`：检查指定目标或路径是否存在。
- `doctor`：只读发现本地 manifest、OpenCode、dsh、Codex 配置和密钥目录，并输出已存在的文件路径。
- `validate`：校验 manifest 的字段、引用关系和 target 能力。
- `plan`：只读计算当前配置与 manifest 之间的差异。
- `adopt`：从现有目标工具配置生成 manifest 草稿。

### 写入功能

- `apply`：备份后写入配置。
- 写前检查文件是否被其他进程修改。
- 写后重新读取并验证结果。
- 任一目标写入失败时回滚本次事务。
- `restore`：恢复最近一次备份。

### 在线功能

- `probe`：检查 endpoint 可达性并依据状态、响应类型和模型列表结构判断 key 状态。
- [x] 独立报告 endpoint 可达性和 API key 是否被接受。
- [x] 缺少 key 时跳过请求。
- [x] 检查 `/models` 响应中的模型数组。
- `--deep`：执行最小流式请求，检查响应是否完整结束，并报告 `stream=complete` 或 `stream=cut`。
- 任何输出都不得包含完整 key 值。

### 密钥管理

- `secrets.env` 作为本地编辑源；密钥运行时从 key 文件、dsh credentials / `.env` 或进程环境只读解析。
- manifest 只保存密钥引用名，不保存密钥值。
- 支持环境变量和文件两类运行时通道。
- 支持检查缺失、重复和未使用的密钥引用。

## 设计原则

### 只读优先

`detect`、`validate`、`plan` 和普通 `probe` 都不应修改配置文件。任何写入动作都必须由明确的 `apply` 操作触发。

### 保留原始内容

目标配置可能包含用户手动添加的 provider、注释、字段顺序和工具自身维护的数据。适配器只修改自己负责的范围，不对整个文件进行无差别重写。

### 事务式写入

写入流程应遵循：

```text
读取并记录原始状态
        ↓
生成计划
        ↓
创建备份
        ↓
再次确认文件未被修改
        ↓
写入目标文件
        ↓
读取并验证
        ↓
成功完成，或恢复所有已写文件
```

### 密钥不落日志

日志、错误信息、测试输出和界面状态中只能显示密钥引用名或脱敏状态，不显示密钥值。

### 核心逻辑与界面分离

CLI 和 GUI 都调用同一套 Rust 核心库：

```text
                 ┌── CLI
llmcfg-core ─────┤
                 └── GUI
```

界面层只负责收集用户操作和展示结果，不直接实现配置合并、密钥处理或回滚逻辑。

## 计划中的项目结构

初期可以先采用单 crate 结构。核心功能稳定后，再拆分为 workspace：

```text
llm-config-rs/
├── README.md
├── Cargo.toml
├── src/
│   ├── main.rs       # CLI 入口
│   ├── config.rs      # manifest 数据模型
│   ├── validate.rs    # 配置校验
│   ├── plan.rs        # 差异计划
│   ├── apply.rs       # 备份、写入、验证、回滚
│   ├── secrets.rs     # 密钥引用与本地密钥通道
│   ├── probe.rs       # endpoint 和模型探测
│   └── adapters/      # 各目标工具适配器
└── tests/              # 行为测试和 fixture 测试
```

后续可能演化为：

```text
crates/
├── llmcfg-core/       # 不依赖具体界面的业务核心
├── llmcfg-adapters/   # OpenCode、dsh、Codex 适配器
├── llmcfg-cli/        # 命令行界面
└── llmcfg-gui/        # 桌面界面
```

## 界面计划

第一版界面只需要覆盖基本操作：

- provider 列表
- provider 新增和编辑
- 模型列表
- endpoint 和 API 类型
- 密钥引用状态
- target 选择
- `detect`、`probe`、`plan`、`apply`、`restore` 操作按钮
- 操作日志和错误提示

初步倾向使用 `egui/eframe`，原因是它可以保持全 Rust 技术栈，适合先实现表单、列表和状态展示。界面不会在核心功能之前开始大规模开发。

### GUI 原型

基础只读 GUI 可通过可选 feature 启动：

```powershell
cargo run --features gui -- gui <manifest-path>
```

当前原型提供中英界面切换、provider 列表与详情、provider 新增/编辑、密钥引用来源下拉选择与状态，以及 OpenCode、dsh、Codex 的只读 plan 预览。启动后会自动发现本地配置路径；“本地配置文件”区域可以刷新路径并选择目标文件用于只读计划预览，顶部可以直接输入并重新加载 manifest。provider 管理页会在后台自动检查各 target 的 endpoint 可达性，并可手动刷新。模型可继续手动添加，也可按编辑器中第一个已选 target 请求 `/models` 列表，再勾选要加入草稿的项目。此请求只在用户点击“获取模型列表”后执行。编辑内容先保存在内存中；写入 manifest 需要指定输出路径并勾选确认。密钥状态只显示来源是否可用，不读取或显示密钥内容。GUI 尚未接入目标配置的 apply/restore 和自定义 target。

## 自定义 target

现有 JavaScript 原型允许用户通过 JavaScript 模块添加自定义 target。Rust 版本通过外部进程协议提供同样的适配边界，不把 JavaScript 运行时嵌入主程序。

使用自定义 target 时显式提供 target id 和适配器程序：

```powershell
cargo run -- plan --target myagent --adapter <adapter-program> <manifest-path> <config-path>
cargo run -- apply --yes --target myagent --adapter <adapter-program> <manifest-path> <config-path> <backup-path> <prepared-path>
```

适配器每次调用都会启动一个新进程。Rust 主程序向 stdin 写入一行 JSON，适配器向 stdout 返回一行 JSON。请求和响应都使用 `protocol: 1`：

```json
{
  "protocol": 1,
  "operation": "read | desired | render | verify",
  "target": "myagent"
}
```

响应统一使用以下外壳：

```json
{
  "protocol": 1,
  "ok": true,
  "result": {}
}
```

失败时返回 `ok: false` 和不包含密钥值的 `error` 字符串。`read` 必须返回 `{ "state": ..., "current": { ... } }`；`desired` 返回一个 provider 对象；`render` 返回 `{ "raw": "..." }`；`verify` 成功时返回空对象即可。适配器进程的 stderr 不会进入用户输出。

最小示例位于 [tests/fixtures/custom-json-adapter.cmd](D:/own_projects/llm-config-rs/tests/fixtures/custom-json-adapter.cmd)，对应 manifest 位于 [tests/fixtures/custom-only.yaml](D:/own_projects/llm-config-rs/tests/fixtures/custom-only.yaml)。

协议边界如下：

```text
Rust 主程序 ── JSON stdin/stdout ── 自定义适配器进程
```

这样可以保留脚本语言兼容能力，同时避免把 JavaScript 运行时嵌入 Rust 主程序。WASM 插件和 Rust 原生插件暂不作为第一版要求。

## 学习路线与开发阶段

### 阶段 0：Rust 基础

- Cargo 项目结构
- struct、enum、trait
- `Result`、`Option` 和错误传播
- 所有权、借用和生命周期
- 模块和测试
- 文件、路径和进程操作

### 阶段 1：只读核心

- [x] 定义 manifest 数据模型。
- [x] 读取和序列化 YAML manifest。
- [ ] 支持读取 JSON、TOML 文件。
- [x] 实现 manifest 配置校验。
- [x] 实现基础路径检查和 OpenCode 配置发现 `detect`。
- [x] 实现 `plan`，保证不写文件。
- [x] 接入 dsh 只读 `plan --target dsh`。
- [x] 接入 dsh 安全 `apply --target dsh`。
- [x] 接入 dsh 安全 `restore --target dsh`。

### 阶段 2：第一个适配器

- [x] 先实现 OpenCode 适配器。
- [x] 支持读取 provider。
- [x] 生成结构化差异。
- [x] 保留非托管字段。
- [x] 添加 fixture 测试。

### 阶段 3：安全写入

- [x] 实现备份。
- [x] 实现写前状态检查。
- [x] 实现写后验证。
- [x] 实现配置提交和回滚核心。
- [x] 实现 `restore` 核心函数。
- [x] 将 `apply` 接入 CLI。
- [x] 将 `restore` 接入 CLI。

### 阶段 4：dsh 适配器

- [x] 研究并实现 `llm-pi-ai.config.providers` 的只读解析与块定位。
- [x] 实现块级渲染，并保留未知字段、注释和非托管字节。
- [x] 确认写入路径不会对整个 YAML 文件进行无条件重渲染。
- [x] 用原 JavaScript 版本的结果进行对照测试。
- [x] 用原 JavaScript 版本生成的 fixture 完成 dsh 渲染结果对照。

### 阶段 5：密钥与在线探测

- [x] 实现 secrets 引用。
- [x] 实现密钥来源检查。
- [x] 实现 endpoint 可达性探测。
- [x] 实现 API key 接受状态判断。
- [x] 实现流式响应和中断分类。

### 阶段 6：Codex 与自定义 target

- [x] 实现 Codex 适配器。
- [x] 支持 Codex Responses provider 表和 profile 模型映射。
- [x] 保留非托管 TOML 表和顶层配置，并支持备份、校验、回滚。
- [x] 设计外部进程 JSON 协议。
- [x] 编写一个最小自定义 target 示例。

### 阶段 7：基础 GUI

- 复用核心库。
- 实现 provider 列表和编辑表单。
- 实现 plan 预览。
- 对 apply 增加明确的用户确认。
- 展示探测结果和脱敏日志。

## 迁移策略

Rust 版本不会一开始替换现有 JavaScript 项目。迁移时采用并行验证：

1. 先用现有 JavaScript 版本生成预期结果。
2. Rust 版本读取相同 fixture。
3. 对比 manifest 校验结果和 plan 结果。
4. 对比写入后的目标文件。
5. 对比回滚、密钥脱敏和 probe 分类。
6. 通过一组稳定测试后，再考虑实际配置迁移。

Rust 版本成熟前，现有 JavaScript 项目继续作为行为参考和可用工具。

## 质量要求

- 默认命令不修改真实配置。
- 测试优先使用临时目录和 fixture。
- 测试中不得使用真实密钥、token 或 cookie。
- 测试输出不得泄漏密钥值。
- 所有写入路径都要覆盖成功、失败和回滚场景。
- 在线探测测试使用可注入的 HTTP 客户端或本地测试服务器。
- GUI 操作必须能够显示明确的成功、失败和待确认状态。

## 当前状态

| 项目 | 状态 |
| --- | --- |
| Rust 项目初始化 | 已完成 |
| manifest 数据模型与 YAML 读写 | 已完成 |
| manifest 配置校验 | 已完成 |
| CLI：`validate`、`list`、`show` | 已完成 |
| CLI：`detect` 路径检查与 OpenCode 配置发现 | 已完成 |
| CLI：`help` / `--help` | 已完成 |
| 自动化测试 | 165 个（119 个核心单元测试、46 个 CLI 集成测试） |
| 只读差异计划 `plan` | 已完成 |
| OpenCode 适配器核心 | 已完成 |
| 安全写入核心 | 已完成 |
| 原子配置替换 | 已完成 |
| CLI：`plan` | 已完成 |
| CLI：`apply` | 已完成 |
| CLI：`restore` | 已完成 |
| CLI：`secrets check` | 已完成 |
| CLI：`probe` | HTTP / HTTPS endpoint、API key 接受状态和 `--deep` 流式分类已完成 |
| dsh 适配器 | 进行中：解析、转换、块渲染、plan、apply、restore 与 JS 对照已完成 |
| Codex 适配器 | 已完成：Responses provider、profiles、plan/apply/restore |
| 自定义 target 协议 | 已完成：JSON stdin/stdout、read/desired/render/verify、plan/apply |
| secrets 管理 | 进行中：离线引用来源检查已完成 |
| probe | 已完成：HTTP / HTTPS endpoint、API key 接受状态和 `--deep` 流式分类 |
| CLI 基础命令与集成测试 | 已完成 |
| GUI | 未开始 |

## 参考项目

原 JavaScript 项目位于：

```text
D:\own_projects\llm-config
```

它包含现有 manifest 结构、目标工具适配器、probe 语义、测试 fixture 和行为测试，可作为 Rust 版本的需求与结果参考。
