# Proposal

## Why

同频需要在现有桌面应用内提供独立 Agent 对话，用户可用自己的模型 API Key，以明确授权的私聊或群聊记录作为上下文。IM 的可靠性与 Agent 的长时外部调用需要独立演进。

## What Changes

- 新增 Agent 工作区、会话历史、模型配置、流式输出、取消、恢复、来源引用及清晰的工具读取状态。
- 对 Go ADK、Crush、Goose、Codex 与 DeepSeek Harness 做源码/许可证对照。先验证已有运行时的本地进程集成和安全约束，根据真实验证确定是否复用，围绕可观察行为设计 Rust 适配与移植。
- 实现按当次任务授权的选中消息读取工具。以当前用户身份逐次经过 Collaboration，并在模型请求前核验会话、成员权限和授权范围。
- 第一阶段支持 Windows 本地独立运行和 BYOK。Agent 对话在本机按同频账号隔离；跨设备同步、后台自治、第三方插件、文件访问、系统命令及向 IM 写入为独立后续能力。

## Capabilities

### New Capabilities

- `desktop-agent-workbench`：Agent 会话、模型流、BYOK、工具授权与 IM 来源引用。

### Modified Capabilities

## Impact

涉及 React SPA 桌面导航和 Agent Surface、Electron Main/Preload 窄 IPC、隔离的本地运行时、Windows 密钥存储与 Collaboration 的用户权限读取路径。增量输出独立于 IM Gateway 和 JetStream 消息热链。
