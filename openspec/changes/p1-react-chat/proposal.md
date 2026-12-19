# Proposal

## Why

S1 的 Electron 安全壳、S2 的真实认证页面以及 S3–S5 的房间/消息/在线投递/同步恢复后端已经实现并自测，但桌面端仍只有技术空态，用户无法通过真实 UI 完成建房、收发、待发确认、已读、撤回与断线恢复。现在必须冻结并实现 P1 的 React 聊天页，才能把已经存在的真实业务链路交付为可用的核心闭环。

本轮还发现一个必要的身份边界：现有 Identity 只支持按 UUID 读取用户，客户端无法凭用户名选择私聊对象或群成员。为保证“真实注册→建房→私聊/群聊”的桌面流程可完成，需要增加一个**精确用户名解析**的最小只读接口；它不是好友、联系人或用户搜索功能。

## What Changes

- 在现有 S1 桌面壳与 S2 auth 之上实现真实聊天：
  - 会话栏显示真实房间摘要、未读和最近可见消息；
  - 支持新建私聊/群聊、按用户名查找成员、查看成员、添加/移除/禁言/退出（按现有角色和房间类型规则）；
  - 房间历史、分页前插、虚拟列表、底部跟随、发送/待发/ACK/失败/待确认、实时接收、已读、撤回及 tombstone；
  - 真实默认、加载、空、错误、权限、离线/重连、同步重置和局部失败状态；
  - 960×640 / 1280×800 / 1440×900 真实 Electron 与 390px renderer 开发检查；沿用 shadcn/ui 中性语义主题、对比度 ≥4.5:1、键盘/焦点/44px/reduced-motion 和无整页横向溢出要求。
- 正式实体只使用一份 TanStack Query 缓存；HTTP 历史与 WS 事件按 id/seq/version/tombstone 合并，迟到的 REST 不得覆盖更新的 WS 实体。Zustand 只保存草稿、本地交互、待发展示和连接展示；不建立第二份正式实体缓存。
- 待发消息先以账号/房间/`client_msg_id` 持久化到 IndexedDB，再发送一次；ACK 只确认原 pending，不从最小 ACK 伪造新版消息；结果未知时展示待确认/显式重试，重试复用原 ID；存储失败明确提示且不发送。
- Electron Main 保持长期 access/refresh token 和一次性 WS 票据，renderer 不获得长期 token，也不直接访问 HTTP/WS。Main 增加受控的 HTTP API 桥和 WS 传输，只接受固定路由/方法/查询白名单、受控请求体与有界响应；renderer 原有 `connect-src` 约束保持不放宽。
- 连接管理具有独立于房间切换的生命周期：账号/会话 generation 隔离旧回调，退出/StrictMode/刷新取消旧请求、订阅和定时器；断线后按有界退避重连并触发目录与房间恢复，切换房间不重连。
- 落地 S5 客户端合同：独立控制/目录进度与房间内容进度、history baseline / after_change、固定轮次、过滤空页推进、客户端缓冲与补拉并发上限、`reset_required` 分域处理；reset 不删除未确认待发。
- 增加 Identity 的精确用户名解析接口和 UI 使用；不增加用户列表、模糊搜索、好友关系或联系人体系。
- 补充真实 Electron E2E、纯状态失败基线、可访问性/响应式/虚拟列表/中文 IME/刷新待发/账号隔离/断线恢复证据；更新 S1 既有安全与打包回归，保持其不退化。

不做：消息编辑（P1 明确不支持）、文件/图片/语音消息、通知、Social/好友/动态、全局搜索、视频/RTC、生产部署、签名发布、提交/推送/归档；不修改遗留 Java/Vue 工程。

## Capabilities

### New Capabilities

- `react-chat`: Electron 内真实房间与聊天 UI、room/member 操作、消息历史/实时/待发/撤回/已读、TanStack Query 合并、AI-free 状态与恢复、可访问性和真实桌面验收。
- `identity-user-lookup`: 已认证用户按精确用户名解析公开资料的最小 Identity 接口，用于新建会话和添加成员。

### Modified Capabilities

无。当前仓库尚无已归档的 `openspec/specs/` 主规格；本 change 新增上述两个能力规格，不改依赖图、消息事实表或 Realtime 协议。

## Impact

- `syncwave-web`：renderer 的 rooms/chat/待发/连接/同步功能、Main/Preload 的受控网络桥与 WS 传输、shadcn 组件补充、测试与打包回归。
- `syncwave-rust/services/identity`：新增精确用户名路由及真实集成测试；无数据库迁移。
- 依赖：新增 `zustand` 与 `@tanstack/react-virtual`（已确认真实用途与版本）；新增 shadcn `Textarea` 源码。不引入第二套 UI 框架或第二份正式实体缓存。
- 文档：新增 chat Design Freeze、更新桌面 UI 合同/README 中的 S6 边界和运行命令；S6 证据目录绑定最终 revision。
- S1 安全/打包合同需按 S6 的受控 Main 网络桥扩展测试，但 CSP、导航、新窗口、权限拒绝和 token 不进 renderer 的边界不得退化。
