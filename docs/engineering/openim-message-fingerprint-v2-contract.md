# OpenIM 消息元数据与请求指纹 v2 契约（任务 3.3）

> **单一最终版本说明（2026-12-18 用户指令）**：按用户要求，只保留当前唯一最终版本。本文件中关于 v1/v2/v3/v4 多协议/多版本、旧客户端拒绝或迁移、旧 token 重置、旧数据/旧消息兼容、双版本解码、回填和旧证据兼容的段落只作历史档案，不再作为实现或验收要求；相关旧版本代码/测试须在对应最终化任务中直接替换或删除。

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。对应 [tasks](../../openspec/changes/openim-im-parity/tasks.md) 3.3。客户端字段/帧形状以 [WS v5 协议契约](openim-ws-v5-protocol-contract.md) 为准；11 个有效 Options 与处置分类以 [Options 契约](openim-message-options-disposition-contract.md) 为准。本文件固定消息接受校验、请求指纹版本兼容和内部事件/数据库的元数据字段。

状态：**任务 3.3 完成**——接受校验、v1/v2 指纹、选项重算、元数据/选项通过消息主链持久化，以及真实 PostgreSQL/Redis/NATS/Identity/Files 的接受与旧行兼容测试已通过。任务 3.9 已在真实服务栈上通过 HTTP 接受→Redis/JetStream→PostgreSQL/v5 WS 的幂等重放、同键内容/选项冲突和 metadata 传递验证（[任务 3.9 证据](evidence/openim-im-parity/phase3/20261218-v5-e2e/REPORT.md)）；v5 WebSocket 的 metadata 解析/帧输出仍属任务 2.3，完整 v5 客户端矩阵仍属 8.17。

## 1. 客户端 metadata 与服务端校验

v5 客户端只可提交协议第 2 节列出的 metadata 字段（`is_online_only`、`not_offline_push`、`at_user_id_list`、`at_all`、`attached_info`、`ex`、`offline_push_info`、`client_format_version`）；`options`、`sender_platform` 及其他服务端字段永远不是客户端输入。HTTP 接受入口使用同一严格结构（未知字段拒绝）；Gateway 的 v5 严格解析由任务 2.3 接线。

服务端在接受阶段执行：

- `at_user_id_list` 超过 1000 个或含重复 ID、`attached_info`/`ex` 超过 4096 UTF-8 字节、`offline_push_info` 各字段超过 v5 上限、`client_format_version` 不在 `1..=2147483647` 等形状/范围错误 → `invalid_request`。
- `is_online_only=true` 与保留 `stream` 内容的组合 → `invalid_option`。当内容类型本身尚未由 3.3 接入时（`typing`/`stream` 的有效组合），后续内容校验返回 `invalid_content_type`；全类型支持由 8.1/8.2、非历史处置由 3.4/3.5 完成。
- `at_all=true` 用于非群聊，或 `at_user_id_list` 包含当前不 active 的房间成员 → `invalid_mention`。群聊内 @all 不额外施加基线未要求的 admin-only 限制；发送者 active 成员、禁言、全员禁言和角色门禁仍按发送权限既有规则检查。
- `sender_platform` 不来自客户端。公开 HTTP 接受入口从 Identity `sessions/verify`（现在返回其设备记录的 `platform`）派生；空/缺失或超出 1..32 Unicode 字符、128 UTF-8 字节时归一为 `unknown`。Realtime Gateway 到 Collaboration 的内部 send 路径目前仍传 `unknown`，待任务 2.3 接线设备平台；不得为此信任客户端的平台声明。

3.3 接受的内容类型为既有 `text/plain`、`image`、`file`、`sticker` 以及 `custom`（保留原始字符串）；全局 content 上限由 8,192 扩到 **65,536 字节**，与 0008 数据库约束和 v5 契约一致。其余 OpenIM 类型仍由任务 8.1/8.2 接入，不能把本文件当作全类型支持声明。HTTP 接受入口的原始请求体上限同步调到 512 KiB，以容纳最大 content 和 metadata。

## 2. 请求指纹版本

幂等键仍是 `(room_id, sender_id, client_msg_id)`。版本存储在 DB `messages.request_fingerprint_version`、Redis `IdempotencyRecord.request_fingerprint_version`（旧 JSON 缺省为 1）以及内部消息事件的同名字段中（旧事件缺省为 1）。

- **v1（历史）**：`SHA-256(content_type || 0x00 || content)`，只保存于已经存在的旧消息/旧幂等记录。只读兼容，不再用于新接受。
- **v2（新消息始终使用）**：覆盖 content 与所有会影响处理/显示语义的客户端 metadata。即使 metadata 全为默认值，新接受的记录也写 version 2。v2 的精确二进制输入如下（`LP(x)` 表示 8 字节大端长度前缀后接 x 的 UTF-8 字节；数字按固定宽度大端写入）：

```text
SHA-256(
  "syncwave.message.request.v2\0"
  || LP(content_type)
  || LP(content)
  || u8(flags)                  // bit0=is_online_only, bit1=not_offline_push
  || u64_be(at_count) || each at_id as i64_be
  || u8(at_all)
  || LP(attached_info)
  || LP(ex)
  || u8(offline_push_info_present)
  || if present:
       LP(title) || LP(desc) || LP(ex_compat) || LP(ios_push_sound)
       || i32_be(ios_badge_count)
  || i32_be(client_format_version)
)
```

`offline_push_info` 存在时，字段缺失按 0/空字符串规范化；`at_user_id_list` 保持有效输入顺序（唯一性在校验阶段保证）。`sender_platform`、服务端算出的 effective `options`、房间/发送者等由幂等键或服务端上下文确定的字段不在客户端请求指纹中。v2 版本前缀和上述布局是冻结契约，变更必须使用 v3 并保留旧版本解码。

测试向量（独立计算并固定于 `message_metadata` 单元测试）：

- v1 `text/plain` + `hello`: `97ef98f924d843749ab0e7f56c8362af9c86e7d214492543f8dbfb6cdf679037`
- v2 默认 metadata + `text/plain` + `hello`: `fe8ab46dc1546233873c0e706f690ab6cd34eb34cd17b0d7325131b1bbadd474`
- v2 样例（`not_offline_push=true`, at `[123,456]`, at_all, attached/ext, offline title/desc/ex/sound/badge=3, format=1）: `6abe7fafbe3ae2179771ec5a077e68f66fb6722e67bca3446ab612fb0ca91108`

## 3. 旧消息和旧幂等状态的兼容规则

- 读取 DB 或 Redis 中已存的指纹版本。version 2 只按 v2 比较；version 1 需同时满足：(a) 新请求的 `content_type`/`content` 按 v1 公式得到旧 `request_hash`；(b) 请求 metadata 为**旧客户端等价默认值**（两个客户端 flag 为 false、at 列表为空、at_all=false、attached_info/ex 为空、offline_push_info 缺失、client_format_version=1）。任一语义 metadata 非默认 → 同键 `message_conflict`，不产生第二条消息。
- 旧 DB 行按 version 1 返回原接受身份；旧 Redis `Accepted` 记录同理。旧 Redis `Claimed/Ready` 记录可用旧 v1 身份完成发布，事件保留 version 1 和旧 hash。version 2 记录/消息不能被 v1 请求匹配。未知版本按冲突/毒消息失败，不能静默降级。
- DB 写入必须保存 `request_fingerprint_version`；不能只保存一个无版本的 hash。旧行默认 1，其 content 指纹仍可无限期复验。

## 4. 内部事件与持久化

`message.accepted` / `message.created` 数据在兼容旧解码的前提下新增：

- `request_fingerprint_version`（缺省 1，新事件为 2）；
- `client_flags`（仅两个原始客户端声明，缺省 false；不进入 v5 客户端事件 metadata）；
- `metadata`：`sender_platform`、11 键有效 `options`、`at_user_id_list`、`at_all`、`attached_info`、`ex`、`offline_push_info`、`client_format_version`；旧事件缺失时取 `sender_platform=unknown`、Options 为普通用户消息默认 11 键、其余空/默认。

to_redis 与 msgpersist 会按事件版本重算指纹；v1 事件还必须满足旧 metadata 默认条件，v2 事件必须匹配 v2。msgpersist 将全部 metadata 和 `request_fingerprint_version` 写入 `messages`（`options` 为精确 11 键对象），因此这些字段不在内存/推送瞬间丢失。任务 3.3 时内部事件信封的 `schema_version` 曾保持 1；任务 3.7 已将其切换为 2，`message_transfer`/`message_persist`/`realtime-push` 同时接受 v1/v2（与请求指纹 v1/v2 是独立版本字段），详见 [内部消息事件切换契约](openim-message-event-cutover-contract.md)。

## 5. 验证与证据

- 单元测试：v1/v2 冻结向量、每个语义字段变化、metadata 大小/重复/版本校验、旧事件缺省解码、旧记录/v1 行匹配规则、普通消息与 `is_online_only` Options 重算。
- 真实集成测试：[message_metadata_integration.rs](../../syncwave-rust/services/collaboration/tests/message_metadata_integration.rs) 使用真实 Identity、PostgreSQL、Redis、NATS JetStream、运行中的新 msgtransfer/msgpersist 和 Files；覆盖 text/image/custom 接受、options/各 metadata 与 fingerprint version=2 写入真实 `messages`、同键同请求重放、同键改变 metadata 冲突、非法选项/非法 @/伪造 `options`、私聊 @all、seed 的 v1 旧行重试返回原 ACK 且新语义 metadata 冲突。原始日志和迁移/回滚前置证据见 [任务 3.3 证据报告](evidence/openim-im-parity/phase3/20261218-metadata-acceptance/REPORT.md)。
- 已验证范围不等同于完整 v5 网络客户端、全量 Options 矩阵或最终独立验收通过；任务 3.4/3.5/3.9 的自测证据已补齐，剩余真实 v5 客户端/完整矩阵/最终验收由任务 2.3/8.17/12.10 负责。
