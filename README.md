# 同频 · Syncwave

面向 Windows 的桌面即时通讯与协作平台。在一个工作区里聊天、管理群组、分享文件、浏览朋友圈和发起音视频通话。后端使用 Rust，桌面端使用 Electron 和 React。

[快速开始](#快速开始) · [验证结果](#验证结果) · [架构与目录](#架构与目录) · [旧版源码](https://github.com/shutu-hub/devSphere/tree/legacy/java)

<p align="center">
  <img src="docs/screenshots/group-chat.png" alt="同频 Windows 桌面端的群聊、会话列表和群资料" width="880">
</p>

## 产品能力

- **聊天与群组** · 单聊、群聊、好友申请、群成员管理、历史消息、已读、撤回和断线补齐。
- **文件与动态** · 图片、文件和表情收藏。朋友圈支持图片、视频、点赞、评论和可见性控制。
- **音视频通话** · 单聊和群聊的语音、视频、窗口共享。加固 Go 媒体节点用于当前产品验证，Rust SFU 正在完成弱网、容量与替换验收。
- **本地 Agent** · 通过桌面工作区发起模型对话。访问选中的聊天内容需要用户授权，普通会话记录保存在本机。

<table>
  <tr>
    <th width="50%">朋友圈</th>
    <th width="50%">群视频通话</th>
  </tr>
  <tr>
    <td><img src="docs/screenshots/moments.png" alt="同频朋友圈封面与图片动态"></td>
    <td><img src="docs/screenshots/group-call.png" alt="同频三端群视频通话，画面来自合成摄像头素材"></td>
  </tr>
</table>

截图来自打包 Windows 客户端的测试环境，使用测试账号与合成媒体。

## 快速开始

需要 Rust **1.93.0**、Node.js **24.24.0** 和 pnpm **10.10.0**。开发环境使用 PostgreSQL、Redis、NATS JetStream 和 MinIO。

1. 按 [本地运行手册](docs/engineering/im-operations-runbook.md#4-首次启动顺序) 准备隔离的依赖、数据库迁移和服务配置。
2. 构建 Rust workspace，安装桌面依赖并启动开发版。

```powershell
cargo build --manifest-path syncwave-rust/Cargo.toml --workspace --locked
pnpm --dir syncwave-web install --frozen-lockfile
pnpm --dir syncwave-web dev
```

构建 Windows 本地预览用 `pnpm --dir syncwave-web pack:dir`。环境变量、服务地址与真实端到端测试入口见 [后端指南](syncwave-rust/README.md) 和 [桌面指南](syncwave-web/README.md)。

## 验证结果

| 场景 | 规模与结果 |
| --- | --- |
| 消息压测 | 双 Gateway，**500 个在线端**，50 条文本/秒持续 **10 分钟**。**30,000 条文本全部落库，1,500 万次端侧接收**，该轮零漏槽、零顺序错误。在线尾延迟 P99 为 **2.864 秒**。 |
| 健康 UDP 直连 | 同机低负载，语音和视频各 **1,000 通全部通过**。接听后首音 P95 **674 ms**，首帧 P95 **796 ms**。 |
| TURN/UDP 弱网 | 同机低负载，语音 **998/1,000**，视频 **999/1,000**。首音 P95 **2.174 秒**，首帧 P95 **2.539 秒**。 |
| RTC 容量与 Rust 候选 | Go 在 **20 群、320 席**的满载试次中，**7,500 条订阅均低于接收门槛**。Rust 的两次 **240 kbps** 原样复跑均未通过摄像头与共享并发场景的完整画质要求。 |

这些数据对应各自的隔离拓扑和构建产物。测试条件、失败分母与复现入口见 [验证说明](docs/engineering/benchmark-summary.md)。

## 架构与目录

Collaboration 管理消息、成员与呼叫权限，Realtime 负责设备连接和事件投递，媒体节点负责音视频转发。持久业务服务各自管理数据库和迁移。

| 目录 | 职责 |
| --- | --- |
| [syncwave-rust/services](syncwave-rust/services) | Identity、Collaboration、Files、Social、Notifications 和 Realtime |
| [syncwave-rust/media/sfu](syncwave-rust/media/sfu) | Rust 媒体节点 |
| [syncwave-rust/deploy](syncwave-rust/deploy) | 开发环境、运行配置和 Go 媒体节点构建 |
| [syncwave-web](syncwave-web) | Electron Main/Preload、React 工作区和桌面回归 |
| [openspec/changes](openspec/changes) | 功能契约、设计和实施任务 |

开发前可查阅 [模块与数据归属](docs/refactor/technical_architecture.md#当前源码模块)、[开发规范](docs/engineering/development-standards.md) 和 [验收标准](docs/engineering/acceptance-standard.md)。

项目许可证为 [Apache 2.0](LICENSE)。桌面第三方组件归属见 [声明文件](syncwave-web/public/THIRD_PARTY_NOTICES.txt)。
