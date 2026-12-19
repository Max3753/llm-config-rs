# Contributing

感谢参与 `llm-config-rs`。提交代码前，请先通过以下检查：

```powershell
cargo fmt --check
cargo check --features gui
cargo test --features gui
git diff --check
```

## Pull request

- 每个 Pull Request 只解决一个主要问题。
- 说明行为变化、兼容性影响和验证方式。
- 为 bug 修复补充回归测试；测试 fixture 只能使用占位 endpoint 和密钥引用。
- 不要提交真实 API Key、Token、Cookie、密码、用户配置或本地构建产物。
- 涉及目标配置写入时，说明备份、回滚和失败处理是否覆盖。

## Commit and review

保持提交信息简短并说明目的。维护者会重点检查配置写入边界、密钥值是否泄露、跨 target 行为和 Windows GUI 兼容性。
