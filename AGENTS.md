# Repository Guidelines

## 项目结构与模块

- `src/lib.rs`：插件入口，注册命令、视图和 endpoints provider，维护扫描缓存。
- `src/scan.rs`：Spring Controller 扫描器；`src/apipost.rs`：Apipost 协议与上传报文。
- `src/http_file.rs`：生成 `.http` 请求；`src/view.rs`：接口树；`src/debug.rs`、`src/debug_view.rs`：调试与展示。
- `plugin.toml`：命令、菜单和权限；`settings.*.json`：连接、调试、上传设置；`icon.svg`：插件图标。
- 提交 `Cargo.lock`；`target/`、`dist/` 是构建产物，不入库。

## 构建与开发

```sh
cargo build                  # 本机逻辑编译
openidea-plugin check .      # 校验清单与产物要求
openidea-plugin build .      # 生成 dist/plugin.wasm
openidea-plugin link .       # 开发期加载当前目录
```

插件 API 为 OpenIDEA 1.22，Rust edition 2024。格式化使用 rustfmt 默认配置，可运行 `cargo fmt --check`。仓库未配置 CI。改动后至少执行 `cargo build` 和 `openidea-plugin check .`，再在 OpenIDEA 中验证实际交互。

## 编码风格与命名

使用 rustfmt 默认的 4 空格缩进；函数、变量和模块用 `snake_case`，类型用 `CamelCase`，常量用 `SCREAMING_SNAKE_CASE`。解析逻辑放 `scan.rs`，协议逻辑放 `apipost.rs`，不要在 `lib.rs` 堆叠实现细节。新增代码补必要的中文注释，解释“为什么”；用户可见文案保持中文。

## 测试指南

仓库暂无自动化测试、覆盖率门槛或测试框架。若补充测试，放在对应模块的 `#[cfg(test)] mod tests` 中，用 `cargo test` 运行。功能改动需手动检查扫描、跳源码、生成 `.http` 和上传流程；只报告实际执行过的检查。

## 提交与 Pull Request

使用 Conventional Commits，例如 `feat: 实现 Apipost Helper for OpenIDEA 0.1.1`；标题用中文概括行为，正文说明用户可见变化、协议修正和验证方式。PR 包含改动摘要、关联 issue、执行过的命令及手动验证步骤；接口树或交互变化附截图。不要提交 `target/`、`dist/`、Token 或本地 `.apipost/` 文件。

## 安全与协议约束

Token 存系统钥匙串的 `apipost-token`，请求头只使用 secret 占位符，禁止写入配置、日志或代码。新增宿主能力时同步更新 `plugin.toml` 的 `capabilities` 和 README。修改上传协议时保留线上兼容处理：同时识别 `team_id`/`teamId`、使用下划线报文、将 id 限制在 15 位数字，并跳过云端已存在接口以避免 `10003` 整批失败。版本号同时更新 `Cargo.toml` 与 `plugin.toml`。
