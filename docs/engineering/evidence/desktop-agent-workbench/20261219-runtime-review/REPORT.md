# 同频 Agent Windows 运行时对照

2026-12-19。Windows PowerShell、Node 24.21.0、独立临时账户目录。只向本地进程发送无敏感数据的初始化与会话请求。未运行供应商回合，也未向任何模型发送聊天记录。

| 候选 | Windows 公布产物 | SHA-256 已和 GitHub Release 对照 | 实际结果 |
| --- | --- | --- | --- |
| Goose ACP v1.64.0 | `goose-acp-x86_64-pc-windows-msvc.zip` | `733FA0D409C484D3CF74F16F2A565A93076A586E54587310B98396650F4488D1` | stdio 初始化 ACP v1 成功，宣布会话读取、列表、删除。使用空 `enabledExtensions` 创建会话成功，隔离目录出现 `sessions.db`。未启用默认插件。 |
| Codex App Server 0.179.0 | `codex-app-server-x86_64-pc-windows-msvc.exe.zip` | `B4F83604A78A086D8F1D0EEDE5C8E13126BE79337B2B2A660A5742770A39B6DF` | stdio 初始化成功。在独立 `CODEX_HOME` 的空工作目录使用 `features.shell_tool=false`、只读 sandbox 和 `ephemeral: true` 开线程，响应 `ephemeral=true`、`path=null`。未通过真实模型工具调用验证隔离。 |

本地源码研究目录 `research/repos/goose` 固定到 `d7dcf763dfddd8e2fe123320fcee593c555406e6`；安装的 v1.64.0 标签指向 `360f14ee4502bc815f57a632632dd516c983e816`。从发行标签核对 `crates/goose/src/acp/server.rs` 的 `initial_session_extensions`、`load_session.rs` 的工具项重放和 `session/session_manager.rs` 的持久化职责。Go 参考 `research/repos/adk-go` 固定 `4e860f2787b95c3d09311819e1a93fb1c436433c`，核对 `runner/runner.go`、`session/service.go`、`tool/tool.go` 的分界，使用 Apache-2.0。两个目录均由仓库规则忽略。

下一轮优先验证 Codex 的临时分支，以真实模型合成标记扫描会话和日志，确认工具返回及输出不会进入普通持久上下文。Goose 的完整 ACP 保留为备选，正式使用时需复核工具持久化；若接入 oi-kit，可用应用自有的状态/存储边界承担此责任。完整 BYOK、取消、上下文恢复、工具摘要和权限仍待 `AGT-RUNTIME` 实测。

[Goose v1.64.0](https://github.com/aaif-goose/goose/releases/tag/v1.64.0) · [Codex 0.179.0](https://github.com/openai/codex/releases/tag/rust-v0.179.0) · [Codex App Server](https://developers.openai.com/codex/app-server) · [OpenSpec](../../../../../openspec/changes/desktop-agent-workbench/design.md)
