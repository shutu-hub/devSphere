# 同频（Syncwave）

同频是以 Windows 桌面为首个交付目标的即时通讯与协作平台。项目包含聊天、文件、朋友圈、呼叫和本地 Agent。各能力的交付状态以对应验收报告为准。

## 代码目录

| 目录 | 职责 |
| --- | --- |
| [syncwave-rust/services](syncwave-rust/services) | 身份、协作、文件、社交、通知和实时投递 |
| [syncwave-rust/media/sfu](syncwave-rust/media/sfu) | Rust 媒体节点 |
| [syncwave-rust/crates/platform](syncwave-rust/crates/platform) | 公共运行设施与协议类型 |
| [syncwave-rust/deploy](syncwave-rust/deploy) | 开发环境、服务配置与媒体节点构建 |
| [syncwave-web/electron](syncwave-web/electron) | 桌面主进程、Preload 与系统能力 |
| [syncwave-web/src](syncwave-web/src) | React 工作区、业务交互和共用组件 |

## 开发入口

- [源码模块与数据归属](docs/refactor/technical_architecture.md#当前源码模块)
- [后端构建](syncwave-rust/README.md) 与 [本地运行手册](docs/engineering/im-operations-runbook.md)
- [桌面开发、构建与测试](syncwave-web/README.md)
- [行为规格与任务](openspec/changes)、[开发规范](docs/engineering/development-standards.md) 与 [验收标准](docs/engineering/acceptance-standard.md)
