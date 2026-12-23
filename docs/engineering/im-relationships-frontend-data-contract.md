# 同频关系链前端数据契约（任务 5.8）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；状态：**契约冻结，适用于后续 11.2/11.5/11.15 前端迁移；6.9 已提供 `/v1/sync` v5 token 与关系片段载体。11.5（2026-12-20）仅放行 `PATCH /v1/contacts` 批量备注写端点并在通讯录登记批量备注 UI；其他关系 HTTP 查询/ID/增量/批量导入端点仍不进入 renderer allowlist，关系集合与未处理计数继续由 v5 完整片段产出**。11.5 的实现与真实 Electron 证据见 任务 11.5 报告。

关联：[关系链契约](im-relationships-contract.md)、[关系链验收计划](im-relationships-acceptance-plan.md)、[G2 联系人/群 UI 合同](contacts-groups-ui-design-contract.md)、[WS v5/sync 边界](im-ws-v5-protocol-contract.md)、关系链证据索引。

## 1. 范围与当前实现边界

- 本契约定义联系人、好友申请、黑名单、备注和批量结果在 renderer 数据层的权威来源、实体身份、缓存/分页/失败、写后收敛、隐私和 Electron 边界；UI Surface 与视觉/无障碍要求继续由 [G2 UI 合同](contacts-groups-ui-design-contract.md) 冻结。
- 当前服务端 `/v1/sync` token 已是 **v5**（6.9）；关系片段仍为 `contacts`、`friend_requests`、`blocks` 完整枚举页段。5.7 已通过真实 Gateway 完成关系片段双设备/重连/失败/撤销验收；现有 G2 UI 在 11.5/11.15 更新本契约前继续使用这些 v5 完整枚举页段作为权威关系集合。
- 任务 5.3-5.6 新增的 HTTP 关系查询/增量/批量端点是服务端权威 API。11.5 仅将 `PATCH /v1/contacts`（批量备注，1..100 个唯一 SnowflakeId + 0..60 字符 remark）加入 Electron Main 的精确 method+path+body allowlist，并在通讯录提供批量备注 Dialog；`GET` 查询/ID/增量、`PATCH /v1/contacts/{user_id}` 之外的其它关系端点和 `POST /v1/contacts/import` 仍未加入 renderer allowlist。任何后续消费都必须先更新 UI 合同、IPC allowlist、缓存/收敛规则和验收用例。
- v5 完成后（5.7 + 11.2/11.5）：关系集合只从同一轮 v5 的 `contacts`/`friend_requests`/`blocks` 全量与增量片段消费；v4 全量枚举和 HTTP 全量列表不得同时作为权威来源。迁移时以明确的版本切换完成，不做混合 v4/v5 单集合读取。

## 2. 权威实体与形状

- 关系实体的正式字段以 [关系链契约](im-relationships-contract.md) 为准：`FriendView{user_id,remark,created_at}`、`FriendRequestView`、`BlockView{user_id,created_at}`、`FriendChange`、`BlockChange` 以及批量导入/备注逐行结果。
- 关系集合不复制公开资料：renderer 不在关系实体中保存 `username`、`display_name`、`avatar_url`、`bio`、`ex`、管理等级或通知设置副本。展示资料以 `user_id` 从 Identity 公开资料路径按需读取并放在独立资料缓存中；资料变化不写回关系缓存。
- 实体唯一键分别为好友/黑名单 `user_id`、申请 `request.id`（同时保留 `requester_id/target_id`）。同一账号切换用户/设备后仍按服务端 ID 识别；不得以显示名、排序位置或客户端临时 ID 替代。
- `remark` 仅为 owner 私有字段；renderer 不得把 A 对 B 的备注展示给 B 或其他用户。`is_friend` 只表达调用者当前关系，不得从 block 列表、错误文本或资料字段推导被谁拉黑。

## 3. 缓存所有权与 key 约定

- 正式关系实体只保存在 TanStack Query；Zustand 仅保存本地选择、表单/弹窗、待确认和临时进度，不建立第二联系人/申请/黑名单 store。
- Query key 必须区分账号/会话命名空间，例如概念上使用 `relations/{accountId}/friends`、`relations/{accountId}/requests/{direction}`、`relations/{accountId}/blocks`；公开资料使用独立 `identity/{accountId}/profile/{userId}` 命名空间。实际 key 不得跨账号复用。
- 每个集合同时保存：已提交的权威集合、当前同步/分页游标、`progress`（是否有未完成页）、`stale/error` 状态和最近一次完整轮次标识。不得把未完成页的临时 map 暴露为正式集合。
- 账号切换、登出、会话撤销或 `reset_required` 时取消在途关系查询，清理关系 Query、页缓冲、游标和本地成功提示；旧账号数据不得泄漏到新账号。既有消息历史按既有消息缓存/只读规则处理，不依赖关系缓存是否清空。

## 4. 全量、分页与合并规则

- **当前 v5 同步（关系片段仍为完整枚举）**：`contacts`、`friend_requests`、`blocks` 按服务端分页顺序合并；任一页段 `has_more=true` 时只能保留旧权威集合并显示真实进度，不能把已收集页当完整集合，也不能因项未出现而删除旧项。页段/整轮失败、取消或非法响应保留旧集合和同一可靠游标。
- **v5 当前实现**：v5 组合 token 是唯一增量传输；每轮须在页段完成后才原子替换集合；`reset_required` 丢弃旧 token/进度并进入完整重建，重建完成前保留旧集合作为 stale 展示，不显示假空/假删除。无效/非当前 token 返回失败时不得继续用旧关系集合作为“当前成功”。
- **申明历史**：当前 v5 `friend_requests` 只含 pending；终态历史只能通过后续允许的 HTTP 查询或 v5 契约取得，不能从 pending 集合反推“没有历史”。未进入 UI allowlist 前不发起这些 HTTP 请求。
- **HTTP 快照/增量（5.3-5.6）**：`/contacts/ids` 与 `/blocks/ids` 的 `snapshot_cursor` 是 owner 版本；`/contacts/changes`、`/blocks/changes` 是该 owner 的关系投影。`next_cursor` 是该投影最后一条事件，不是可跨 relation 合并的全局 owner 游标；任何服务端/受权校验若同时使用两个投影，必须从同一 owner 快照开始并分别消费到各自完成，不能用一条投影的尾游标直接跳过另一投影的事件。renderer 不将这两个 HTTP 投影用作并行权威同步源；v5 才负责 UI 的组合增量收敛。
- 空态只能在完整权威轮次确认集合为空时展示（`has_more=false`、无未完成页）；依赖失败/超时不显示 0 或假空。Realtime BFF 2MiB 上限按 UI 合同的同一码 `sync_response_too_large` 处理：保留旧集合和当前 cursor，在同一 cursor 有界减小 `limit` 重试（最小 1，不无限重试/不截断），其他错误不套用该重试。

## 5. 写入、批量结果与收敛

- 关系写入（发送/接受/拒绝/取消申请、设置/清除备注、解除好友、拉黑/解除拉黑、批量备注）成功后，**不得**用无版本的写响应直接拼出新的权威好友/申请/黑名单集合。必须等待“提交之后开始”的新完整同步轮次（或 v5 提交后的增量片段）再原子替换；等待期间保留旧集合，显示真实“正在更新/列表待同步”，禁用冲突动作。
- 接受申请、解除好友、拉黑等操作会同时影响 friend/request/block 多个集合与消息门禁；UI 不做跨集合乐观删除。操作成功后按统一服务端事实刷新，失败时保留旧集合并显示真实错误；同一请求重复操作按服务端 409/同终态幂等结果处理。
- 批量导入/备注的结果必须逐行检查 `results`，HTTP 200 不代表全部成功。成功行仍需触发权威关系刷新，失败行显示稳定 `code`（`user_not_found`、`friend_request_unavailable`、`invalid_request`、`friendship_required` 等）；不得把部分成功显示为整体成功或整体失败。
- **11.5 批量备注 UI 实现边界**：只对当前好友集合选择 1..100 个目标；remark 留空表示清除，同值行以 `unchanged` 显示；结果逐行展示，写后通过 `runRelationWrite` 等待新的完整 v5 关系轮次确认，失败/重试保留旧集合与真实错误，不直接修改 TanStack Query 关系集合。未处理计数继续由已完整确认的 v5 `friend_requests` pending 集合计算，指定用户查询继续使用既有精确用户名查找和按 ID 读取公开资料的独立资料缓存；本次不新增关系 HTTP 查询端点作为第二权威源。
- 管理员批量导入 `POST /v1/contacts/import` 不加入 renderer/Preload allowlist，也不作为普通用户 UI 入口；管理员操作必须走受权管理通道，结果同样不能替代普通客户端的权威关系集合同步。
- 备注更新只有服务端实际变化才产生事件；UI 对同值/未变化结果按 `unchanged` 呈现，不假造迁移/版本递增。批量备注清空与单条清除遵循同一结果/刷新规则。
- 解除好友/拉黑后既有 direct 房间历史仍可按既有消息历史读取，composer 只读并显示服务端返回的真实门禁原因；新 direct 建聊、新单聊消息、群创建/邀请按服务端好友门禁结果展示，不自动重试或用本地关系恢复权限。

## 6. 失败、错误码与隐私

- 401/会话撤销：停止使用旧 token/旧游标，清理该账号关系 Query 和页缓冲，通过既有单飞 refresh 或重新登录处理；不得用旧缓存继续显示为当前成功或写入。
- 403：`friendship_required` 表示当前非好友/被拉黑通用的关系门禁；`friend_request_unavailable` 表示任一方向黑名单导致不可用；`forbidden` 只用于角色/管理员权限拒绝，UI 不在这两种关系错误间做 block 方向推断或私下展示“谁拉黑了谁”。
- 404：`contact_not_found`、`contact_request_not_found`、`block_not_found` 只表示本调用者可见范围内不存在；不得把 404 当空列表、删除所有行或用它枚举用户。
- 409：申请终态冲突显示真实冲突并重新读取权威状态；409 不等于自动重试成功。503/网络失败：保留旧权威集合和可靠游标，显示可重试错误；不把依赖失败当空集合或删除事件。
- 所有关系响应/错误只包含当前 owner 视图、ID、私有备注/block 关系字段和稳定错误码，不包含公开资料副本、密码/token/allowlist/DSN/内部 URL、blocker 或跨用户事件。数据层不得在日志、埋点、错误 toast 或 Query 持久化中写入这些值。
- 错误文案沿用 UI 合同的中文克制映射，不展示阶段/协议/内部术语或原始服务端错误；用户只能看到可执行的重试/刷新/重新登录路径。

## 7. 多端、历史与验收边界

- 多端收敛以服务端权威同步/增量或受权查询为准，不依赖 WS 偶然送达、本地 key 或页面停留状态。`/v1/sync` v5 token/关系片段与 5.7 后端验收已完成；11.5（2026-12-20）已完成批量备注 UI 并更新本契约的写端点 allowlist，真实 E2E 证据见 任务 11.5 报告；11.15 仍负责最终打包全链路验收。关系多端收敛继续使用 v5 完整枚举刷新，不得把旧 v4 结果声明为 v5 验收通过。
- `/v1/sync` v5 关系片段（5.7）必须验证完整/增量边界、当前最终组合游标、分页失败不前进、无效/非当前 token 不读取旧集合、旧集合保留与双设备重连恢复，才能把 renderer 的权威迁移到 v5。当前 5.8 仅提供关系数据契约和服务端真实并发/隐私测试，不是 UI/同步 v5 验收。
- 后续 11.5/11.15 的契约更新必须包含：
  - Electron Main/Preload 对任何新增关系 HTTP 端点的精确 method+path(+query/body) allowlist，禁止通配/内部路由/任意 host；
  - 联系人、新朋友、黑名单、备注编辑/清除、解除好友、拉黑/解除、批量备注和后续 v5 片段的完整/失败/重试/空态/隐私场景；
  - 真实打包 Electron 与真实后端/Identity/PostgreSQL/Redis/Realtime 的验证；不得以浏览器/静态页/mock 替代；
  - 账号切换/登出/会话撤销清理、管理员导入不在 renderer allowlist、跨用户响应不含资料/blocker/secret。
- 关系链验收计划中 REL-UI-01 至 REL-UI-04 的最终 Electron 证据仍由 11.5/11.15 交付；REL-SYNC-01 至 REL-SYNC-04 的 v5 证据由 5.7 交付，本契约不替代它们。

## 8. 非目标

- 本契约不新增第二套缓存/状态库、轮询器或关系 WebSocket 帧；不实现 UI 页面、IPC 白名单或 Electron 构建；不实现 `/v1/sync` v5 或消息历史协议；不改变关系写事务/锁序/错误码；不引入资料副本或把 block 信息暴露给被拉黑方。
- 当前代码实现与测试证据以 关系链证据索引 和任务 5.1-5.8 证据报告为准；旧 v4 客户端/UI 的历史说明不自动成为 v5 或最终 UI 验收结论。
