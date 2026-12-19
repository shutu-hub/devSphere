# Proposal

## Why

Syncwave 当前已有真实可用的聊天、联系人、群组、文件和表情能力，但 Social 域仍只有边界目录，没有朋友圈/动态能力；用户已明确要求按成熟开源实现（HuLa 的朋友圈模块）制定最终版方案并开始落地。朋友圈是独立于消息主链的内容事实：动态、媒体、可见性、点赞和评论应由 Social 服务拥有，不能塞进 Collaboration 或 Files，也不能以假数据或第二套同步/缓存体系实现。

## What Changes

- 新增可运行的 **Social 服务**（Rust/Tokio/Axum + PostgreSQL）及其独立数据库、迁移、运行时/迁移角色、健康检查、Outbox Worker 和运行配置。
- 实现朋友圈核心闭环：
  - 发布动态：文本 + 0..9 张图片或 1 个视频，`client_moment_id` 幂等，`selected`/`excluded` 指定好友可见性；
  - 查询：好友动态 Feed、指定用户朋友圈分页、动态详情、个人封面；
  - 交互：点赞/取消点赞/点赞列表、一级评论与回复、删除评论、删除动态；
  - 隐私：好友级“不看此人朋友圈”“不让他看我的朋友圈”和发布时的可见范围；
  - 媒体：通过 Files 上传、引用预留/确认/释放、30 秒读取授权和缩略图/原文件读取。
- 扩展既有服务的窄接口，不改变其业务事实 owner：
  - Identity：新增 Social 服务 caller 和会话验证许可；
  - Collaboration：为 Social 提供当前好友快照和批量好友状态内部查询；
  - Files：新增 `moment` 上传用途、`moment`/`moment_cover` 引用、Social 的读取授权 issuer/purpose 与引用校验路由；
  - Electron/React：新增朋友圈入口、Feed、发布器、详情、评论、点赞、隐私设置、封面和文件读取/上传上下文，更新 Main/Preload 的窄 IPC 白名单。
- 新增真实依赖集成测试、真实 Electron E2E、性能/故障/权限证据和独立验收计划。

### Scope

- 本期只做朋友圈（Moments）核心能力，不实现公共时间线、活动发现、H5 分享页或任何联邦能力。
- 本次交付即第一版最终契约；项目按单一当前版本实现，不保留 v4/v5 双版本、旧客户端、旧数据或旧证据兼容分支。
- 朋友圈互动通知的展示与推送由 Notifications 服务负责；本变更不实现通知记录或推送。
- 编辑动态、位置、@提醒、好友标签可见性、评论表情回应/投票、搜索、话题、举报/审核、转发/引用、仅时间范围可见和离线推送不在本变更。
- 本变更不新增 WebSocket 帧，也不扩展统一 `/v1/sync`；朋友圈以 Social 权威 HTTP 查询作为当前读取/恢复路径，后续统一同步接入另行冻结，禁止在 Social 内新建第二套通用同步机制。
- 不改动 legacy Java/Vue 工程，不提交、推送、归档或进行生产部署。

## Capabilities

### New Capabilities

- `social-moments`: Social 服务拥有的动态发布、Feed/详情、媒体、可见性与隐私、点赞、评论、删除、文件引用事件和对外 HTTP 契约。
- `social-moments-client`: Electron/React 客户端的朋友圈入口、发布器、Feed/详情、交互、隐私设置、媒体上传/读取、真实状态与无障碍契约。

### Modified Capabilities

无既有主规格需要修改；Identity、Collaboration、Files 的改动是本变更所需的服务间内部契约，不改变其现有用户功能语义。

## Impact

- 新服务/数据库：`syncwave-rust/services/social`、`syncwave_social` 数据库、`syncwave_social_runtime`/`syncwave_social_migrator` 角色、`social-server`、`social-migrate`、`social-outbox`。
- 受影响服务：`syncwave-identity`（caller/token）、`syncwave-collaboration`（新增 Social 专用内部好友查询）、`syncwave-files`（上传用途、引用类型、grant/issuer、引用校验与 Worker 路由）、`syncwave-web`（Electron Main/Preload、IPC policy、React 页面/缓存/媒体）。
- 依赖：真实 PostgreSQL、Identity、Collaboration、Files、MinIO/S3、NATS JetStream（仅 Outbox 发布文件引用事件）和打包 Electron。
- 详细端点、入参/返回、DDL、SQL、权限与失败语义见 [Social Moments 契约](../../../docs/engineering/social-moments-contract.md)；UI 约束见 [UI 设计合同](../../../docs/engineering/social-moments-ui-design-contract.md)；验收门禁见 [验收计划](../../../docs/engineering/social-moments-acceptance-plan.md)。
