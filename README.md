# 同频 · Syncwave

面向 Windows 的桌面即时通讯与协作平台。在一个工作区里聊天、管理群组、分享文件、浏览朋友圈和发起音视频通话。后端使用 Rust，桌面端使用 Electron 和 React。

[快速开始](#快速开始) · [验证结果](#验证结果) · [技术架构](#技术架构) · [模块与目录](#模块与目录) · [旧版源码](https://github.com/shutu-hub/devSphere/tree/legacy/java)

![同频 Windows 桌面端的用户头像、会话列表、群聊与群资料](docs/screenshots/group-chat.png)

## 产品能力

- **聊天与群组** · 单聊、群聊、好友申请、群成员管理、历史消息、已读、撤回和断线补齐。
- **文件与动态** · 图片、文件和表情收藏。朋友圈支持图片、视频、点赞、评论和可见性控制。
- **音视频通话** · 单聊和群聊的语音、视频、窗口共享。加固 Go 媒体节点用于当前产品验证，Rust SFU 正在完成弱网、容量与替换验收。
- **本地 Agent** · 通过桌面工作区发起模型对话。访问选中的聊天内容需要用户授权，普通会话记录保存在本机。

### 朋友圈

![同频朋友圈封面与图片动态](docs/screenshots/moments.png)

### 群视频通话

![同频三端群视频通话，画面来自合成摄像头素材](docs/screenshots/group-call.png)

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
| 消息压测 | 双 Gateway，**500 个在线端**，50 条文本/秒持续 **10 分钟**。**30,000 条文本全部落库，1,500 万次端侧接收**，该轮零漏槽、零顺序错误。**P50／P95**：服务端受理 **4.26／26.84 ms**，受理到单个在线端收到消息 **8／246 ms**，受理到全部目标端收齐 **13.37／296.76 ms**。 |
| 健康 UDP 直连 | 同机低负载，语音和视频各 **1,000 通全部通过**。接听后首音 P95 **674 ms**，首帧 P95 **796 ms**。 |
| TURN/UDP 弱网 | 同机低负载，语音 **998/1,000**，视频 **999/1,000**。首音 P95 **2.174 秒**，首帧 P95 **2.539 秒**。 |
| 群通话容量 | Go 在同机双节点环境中，两轮完成 **20 群、320 席**的 120 秒满载验证，每轮 **7,500 条媒体订阅全部达标**，20 通均正常结束并完成资源回收。 |

这些数据对应各自的隔离拓扑和构建产物。测试条件、失败分母与复现入口见 [验证说明](docs/engineering/benchmark-summary.md)。

## 技术架构

| 层 | 技术 | 运行职责 |
| --- | --- | --- |
| 桌面客户端 | Electron、React、TypeScript、Vite、shadcn/ui、Tailwind CSS | Electron Main 负责窗口、受控 IPC 与业务网络请求。React 渲染层用 TanStack Query 缓存正式业务数据，用 Zustand 管理草稿、待发和界面状态。 |
| 业务服务 | Rust、Tokio、Axum、Tower、SQLx | 业务服务通过版本化 HTTP 和事件协作。持久业务服务各自管理 PostgreSQL 数据库和迁移。 |
| 实时投递 | WebSocket、NATS JetStream / Core NATS、Redis | JetStream 承载持久事件，Core NATS 向在线节点转发消息，Redis 维护连接租约、路由和缓存。 |
| 对象存储 | MinIO / S3 | 对象存储保存文件和媒体内容，Files 服务管理上传、校验和引用。 |
| 音视频 | WebRTC、TURN、Go SFU、Rust SFU | Collaboration 管理通话生命周期和媒体授权，媒体节点负责音频、视频和共享流的转发。Go 用于当前通话验证，Rust 的替换验收单独进行。 |

- **消息链路** · Collaboration 在 JetStream 确认接收后返回 `accepted`。持久消息分配房间序号后，分别进入 PostgreSQL 持久化和 Realtime 在线投递。客户端断线重连后通过 `/v1/sync` 补齐变化。
- **通话链路** · 发起、接听和结束由 Collaboration 处理，来电与状态变化由 Realtime 推送。客户端取得媒体授权后，通过 WebRTC 连接媒体节点，受限网络可走 TURN 中继。

## 模块与目录

| 模块 | 功能与数据职责 |
| --- | --- |
| [Identity](syncwave-rust/services/identity) | 注册登录、凭据和会话、设备管理、用户资料与个人设置。 |
| [Collaboration](syncwave-rust/services/collaboration) | 联系人与好友、黑名单、群组与成员、会话、消息、搜索、已读和同步。管理通话状态、参会席位、媒体授权和通话摘要。 |
| [Files](syncwave-rust/services/files) | 上传会话、对象校验、文件与媒体元数据、引用与回收、公共表情包。 |
| [Social](syncwave-rust/services/social) | 朋友圈动态、封面、点赞、评论和可见性。 |
| [Notifications](syncwave-rust/services/notifications) | 设备推送令牌、离线通知任务、供应商适配和投递结果。 |
| [Realtime](syncwave-rust/services/realtime) | WebSocket Gateway、在线连接租约、消息与呼叫事件的路由和投递。 |
| [Rust SFU](syncwave-rust/media/sfu) · [Go 媒体节点](syncwave-rust/deploy/rtc-livekit) | 媒体连接、订阅和转发。 |
| [Electron Main / Preload](syncwave-web/electron) | 窗口生命周期、IPC、文件与媒体权限、本地 Agent 运行和存储。 |
| [React renderer](syncwave-web/src) | 按功能组织聊天、联系人、群组、朋友圈、通话和 Agent 工作区。 |
| [Platform](syncwave-rust/crates/platform) | 共享服务配置、健康检查、ID、观测和协议类型。 |
| [部署配置](syncwave-rust/deploy) | 本地依赖编排与各服务的运行配置。 |
| [OpenSpec](openspec/changes) | 功能规格、设计决策、实施任务和验收。 |

开发前可查阅 [模块与数据归属](docs/refactor/technical_architecture.md#当前源码模块)、[开发规范](docs/engineering/development-standards.md) 和 [验收标准](docs/engineering/acceptance-standard.md)。

项目许可证为 [Apache 2.0](LICENSE)。桌面第三方组件归属见 [声明文件](syncwave-web/public/THIRD_PARTY_NOTICES.txt)。
