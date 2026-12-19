# openim-im-parity Phase 11：客户端状态、路由、页面、消息注册表、媒体与验收契约冻结（任务 11.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 11.1。状态：**11.1 客户端契约与验收计划已冻结；11.2-11.15 未实现。** 本轮未改 Rust/DB/NATS/Redis/Web/Electron 源码，未新增迁移，未运行 UI 测试；未提交/推送/归档/部署；未重启或切换 live；未使用 mock。

关联：[客户端契约](../../../../../../docs/engineering/openim-client-contract.md)、[客户端验收计划](../../../../../../docs/engineering/openim-client-acceptance-plan.md)、[OpenSpec client](../../../../../../openspec/changes/openim-im-parity/specs/openim-client/spec.md)、[桌面 UI 合同](../../../../../../docs/engineering/desktop-ui-design-contract.md)、[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[通知契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[对象契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮交付

- 新增 [客户端契约](../../../../../../docs/engineering/openim-client-contract.md)：
  - 保持同一 Electron/React/TypeScript/Vite 单 SPA、HashRouter、TanStack Query 唯一正式缓存、Zustand 本地交互状态、IndexedDB 仅本地耐久、shadcn/theme-blue 与窄 IPC；禁止第二套 UI/缓存/表单/路由和假数据。
  - 最终路由/页面：`/` 消息、`/contacts`、`/moments`、`/search`、`/settings`；真实加载/空/错误/无权限/冲突/离线/重连/恢复语义。
  - 8 类 capability 的全部用户可见入口与真实来源：Identity/资料/设置、Relationships、Groups、Conversations、Messages（完整 token 注册表、Typing/Stream/业务通知/未知降级）、Object/Files 附件/media、Notifications 设置/设备令牌/角标/前后台、Client 自身同步/安全/无障碍。
  - 唯一 WS v5/`/v1/sync` v5、待发 `client_msg_id` 阶段（本地待发→发送中→accepted 无 room_seq→服务端消息/序号/持久化→失败/未知）、历史/搜索/流式/媒体/重连恢复，禁止重复气泡/假完成/未知重发。
  - 媒体真实权限/采集/上传（单请求/分片/表单）/取消/重试/预览/播放/下载；未授权/失效/假设备错误。
  - 通知设置、系统通知权限、设备 token/后台/角标、多设备独立；禁止假送达/绕过免打扰。
  - 桌面 UI 合同/对比度/键盘/焦点/ARIA/触控/reduced-motion/960×640/响应式；Electron 安全边界、窄 IPC、CSP/导航/权限/跨账号隔离；Windows 预览真实打包 E2E；明确不用浏览器 mock/dev server 代替。
- 新增 [客户端验收计划](../../../../../../docs/engineering/openim-client-acceptance-plan.md)：映射 5 个 OpenSpec Requirement，覆盖 CLI-AUTH/ID/REL/GROUP/CONV/ONLINE/NAV/MSG/MEDIA/STREAM/OP/SEARCH/NOTIFY/SYNC/SEND/PERF/PACK/A11Y 场景和 11.2-11.15。
- 同步更新 OpenSpec design 的 `openim-client` 行、总体验收计划、程序计划 §3.43、证据索引、Web README；任务 11.1 勾选，11.2-11.15 保持未勾选。
- 本轮仅文档/契约/验收计划/来源/OpenSpec/链接检查；未改 Rust/DB/NATS/Redis/Web/Electron 代码，未运行真实打包/UI/媒体/通知测试。

## 2. 来源与约束

- 以 `openim-client` OpenSpec、现有桌面 UI 合同、S6 Chat Design Freeze、WS v5、消息/通知/对象契约和当前 Web/Electron 单 SPA/窄 IPC 架构为来源。
- 明确最终 UI 不新增第二套 UI/缓存/主题/代理或 mock 数据；正式实体统一 TanStack Query，Zustand/IndexedDB 只本地；Main 保持 token/服务边界，renderer 不接触凭据/长期对象 URL/MinIO/内部 URL，IPC 仍需逐方法 schema 校验。
- 真实打包 Electron 与真实后端/E2E 归 11.15；现有 S6/G2/Files/Stickers/Moments 证据仅作回归基线，不能替代 11.x 当前最终协议/页面验收。

## 3. 检查结果

| 检查 | 结果 | 日志 |
|---|---|---|
| OpenSpec 两个 change strict valid | 通过 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 任务进度 | **57/126**，remaining 69，task_id=99，11.1 done=true | [openspec-progress.log](logs/openspec-progress.log) |
| 11.1 证据检查 | **15/15** | [client-evidence-check.log](logs/client-evidence-check.log) |
| Markdown 相对链接 | **2577 条全部存在（101 个文件）** | [links-check.log](logs/links-check.log) |
| Git/工作树/证据哈希 | HEAD/分支与 11.1 文档范围 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |
| 环境 | 仅文档核对；未启动/重启/切换任何容器或 live | [environment.log](logs/environment.log) |

## 4. 限制与下一步

- **11.2-11.15 尚未实现**：最终 v5/sync 接入、页面/路由迁移、消息类型/媒体/流式/搜索/通知设置 UI、联系人/群/会话/已读/待发 UI、在线状态 UI、桌面 UI/无障碍、性能、真实打包 Electron E2E 和安全验收均未执行。
- 现有 Web/Electron 仍是历史/部分 v5 状态，不能据本契约宣称页面迁移、完整消息类型 UI、搜索、流式或通知已完成；S6/G2/Files/Stickers/Moments 证据只作回归基线。
- Notifications 9.x、对象 10.2-10.7、消息 8.2/8.6 等后端实现仍未完成，本客户端契约中的对应 UI/真实链路依赖这些能力；未运行任何 UI 测试或 Electron E2E。
- 未提交/推送/归档/部署；未清库/切 live；未使用 mock 或内存替身。

## 5. 主要文件

- [openim-client-contract.md](../../../../../../docs/engineering/openim-client-contract.md)、[openim-client-acceptance-plan.md](../../../../../../docs/engineering/openim-client-acceptance-plan.md)
- [OpenSpec client spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-client/spec.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)
- [总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[Web README](../../../../../../syncwave-web/README.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
