# Tasks

## 1. 配置、令牌与错误合同

- [x] 1.1 在 Collaboration 配置新增必填 `SYNCWAVE_SYNC_TOKEN_SECRET`（最小 32 字节、启动校验、示例/本地 env、绝不输出密钥）；增加 `hmac`/`base64` 依赖。验证：缺失/过短配置真实启动失败且日志不含密钥；示例与本地 env 不提交秘密。
- [x] 1.2 实现 `sync`/`room` 两类 opaque token 编解码与 HMAC-SHA256 校验：`v1.<payload>.<sig>`、base64url no-pad、kind/version/uid/did/sid（room 另含 room_id/membership_epoch）绑定、常量时间校验、无独立 TTL。验证：单元/契约测试覆盖篡改、错误 kind、跨用户/设备/会话/房间、未知版本；token 不可由客户端构造。
- [x] 1.3 扩展 HTTP 错误 envelope：保留既有字段，只在 `reset_required` 加 `reset_scope`（`sync`/`room`）；Realtime BFF 透传/映射 Identity 与 Collaboration 的 400/401/403/404/409/503，不把依赖失败变成空页。验证：真实接口错误契约与 S2–S4 错误回归。
- [x] 1.4 确认本阶段不新增业务表/迁移、不改变 Realtime 无 PostgreSQL 约束；核对既有 `user_control_events`/`room_events`/`room_members` 索引足以支撑分页。验证：migration/schema 契约、Realtime 配置负向检查、SQL EXPLAIN/实际查询证据。

## 2. Realtime `/v1/sync` 与 Collaboration 内部同步

- [x] 2.1 实现 Collaboration `GET /internal/v1/sync`：只允许 Realtime caller，校验受控身份头，读真实 `user_sync_counters`/`user_control_events`/`room_members`/`rooms`；固定 H、控制 `(old,H]` 分页、初始 floor 起点、轮次完成与下一轮、floor/上界 reset；每页短只读事务、不跨页持事务。验证：真实 PG 下的 H 固定、新事件延后、floor 缺口/回退 reset、并发读写测试。
- [x] 2.2 实现全部 visible active 房间摘要的 `room_id ASC` keyset 分页：每页 `limit+1` 判 has_more、当前 membership/epoch/role/join_seq/last_read_seq/acl/last_seq/last_change_seq/has_unread/最近可见消息、当前状态允许 H 后变化；空页/过滤仍推进。验证：一页不足、多页、新建/移除/重入房间、空房间、非成员隔离、单页缺席不删除的协议测试。
- [x] 2.3 实现 Realtime 外部 `GET /v1/sync` BFF：真实 Identity `sessions/verify`、不信任客户端身份头、转 Collaboration 内部同步并返回真实 body/token；BFF 不读 PG、不解析 token、不复制目录逻辑。验证：真实 auth/依赖失败/伪造头/跨设备 token/Identity 撤销与 S4 回归。
- [x] 2.4 补充同步契约测试：每页 token 绑定身份/H/位置、limit 默认 50/最大 100、控制/目录 done 语义、空页与响应丢失重放、错误 code/scope；真实 HTTP（Realtime + Collaboration + Identity）执行。验证：服务真实启动与独立 PG 数据核对。

## 3. History baseline 与房间 after_change

- [x] 3.1 修改消息历史读取：保留 before_seq/after_seq，同一只读快照读 active membership、消息页与 `rooms.last_change_seq`，返回 `change_token` baseline（membership_epoch+upper=upper=scan_seq）；后续历史页不跳高客户端 mutation cursor 的协议测试。验证：真实 PG 线程并发发送/撤回时 baseline 可证明、S3 历史/可见性回归。
- [x] 3.2 实现 `after_change` 模式：与 before/after 互斥、空参建立当前 baseline、固定 `upper` 分页 `(scan,upper]`、按实际 scan_seq 推进、limit+1/has_more、空/过滤页推进；对扫描消息批量读当前最新实体/tombstone，按当前 epoch 与原 `room_seq > join_seq` 过滤。验证：多页、过滤空页、重复实体、低版本消息、撤回 tombstone 的真实 PG 测试。
- [x] 3.3 实现 after_change 每页身份/room/epoch/floor/上界复验与 reset：400 invalid_cursor、403 not_room_member、404、409 reset_required/room；身份或 epoch 改变、日志前缀裁剪、上界回退不得空页/跨 epoch 继续。验证：真实受控裁剪、并发移除/重入、跨设备/跨房间 token 测试。
- [x] 3.4 真实协议客户端验证 history baseline + after_change 闭环：初始空缓存 history/基线、后续新增/撤回、后续历史页不跳 cursor、离线重连补拉与独立 PG 终态。验证：HTTP 真实入口和数据库/日志核对，不能用内存模型代替。

## 4. 早期撤回与真实事件链

- [x] 4.1 实现 `POST /v1/rooms/{room_id}/messages/{message_id}/recall`：Identity auth、房间/成员/消息统一锁顺序、sender/可见性/mute 规则、版本与 tombstone、错误码、重复/并发幂等。验证：真实 PG 事务与 HTTP 负向/并发测试；非 sender/非成员/不可见/已移除分别拒绝。
- [x] 4.2 撤回同事务写 `rooms.last_change_seq`、`room_events`、`outbox_events(message.updated)`；不含正文、不改 last_seq/request_hash/client_msg_id/created_at/minimal ACK；验证：真实独立 DB 查日志/Outbox 各一次、原键相同指纹重放 ACK 不变/异指纹冲突、移除 sender 新键拒绝、重入旧消息可见性。
- [x] 4.3 扩展 Outbox subject 映射与 Router/Gateway：`message.updated` 由真实 Worker 发布 JetStream；Router 校验 message aggregate/room/version、按当前成员快照与原 room_seq 过滤；Gateway 接受并转发节点帧。验证：真实 Outbox/Router/双 Gateway，成员 A 原消息前加入、B 原消息后加入、C 已移除的投递边界；DLQ/fail-closed 回归。
- [x] 4.4 验证撤回事件的真实链无正文泄露：JetStream payload、Outbox 行、Router 目标帧、Gateway WS 帧均无原正文/凭据；tombstone 元数据完整、事件/版本/ACL 一致。验证：真实 stream/HTTP/WS 抓取与安全扫描。

## 5. 独立校准与协议级客户端

- [x] 5.1 将校准窗口写入 S5 README/协议 fixture 合同：基础 30s、±20% 抖动、最大陈旧 90s、每轮 4 页 limit=50、1 sync/2 room 补拉并发、256 帧/1MiB/30s 缓冲；正常 WS 事件触发 HTTP sync 计数为 0。验证：真实客户端计数与失败分母记录。
- [x] 5.2 实现真实协议级 Node 客户端夹具：通过真实 HTTP `/v1/sync`、`after_change`、Identity/WS/Realtime 运行初始/重连/漏尾校准；在客户端边界丢弃最后一条已收到变化以覆盖健康 WS 静默漏尾，校准在 90s 窗口内发现并补拉；超限/超时保留旧 token。验证：真实服务运行、计数/时间窗口/失败结果保存。
- [x] 5.3 校准测试不冒充分面：正常 WS 到达事件只合并，不产生 `/v1/sync` 请求；服务端不新增逐事件自动同步；报告明确 S4 Core NATS 服务端丢失事实与 S5 客户端漏尾校准的区别。验证：HTTP 请求日志/夹具计数、Router/WS 不产生同步调用。

## 6. 失败基线、真实集成、并发与预算

- [x] 6.1 编写失败 baseline（故意缺陷/错误期望夹具）：首轮未合并全部页就提交 H、过滤空页不推进、旧 epoch 覆盖新成员、WS 新版本直接跳 mutation cursor、恢复缓冲/预算超限不取消；这些断言必须非零失败。随后正确协议客户端在相同真实数据上通过。验证：基线命令退出码/失败项与修复后通过对照。
- [x] 6.2 真实并发/故障集成：跨页新群/移除/重入、低 ID 晚到房间、离线后早期撤回无新消息、过滤/合并空页、控制/房间日志真实受控裁剪、Identity 会话撤销/换设备、epoch 改变 reset；独立 PG 账号/事务核对。验证：真实 PG/Identity/NATS 服务，保留失败分母。
- [x] 6.3 真实撤回 E2E：发送→撤回→独立 DB 核对 tombstone/版本/日志/Outbox→JetStream→Router→可见成员 Gateway WS；非成员/加入前/移除后不收到，原键/新键/踢出/重入语义覆盖。验证：双 Gateway + 单 Router + 真实 Outbox/Identity/Collaboration。
- [x] 6.4 真实预算：`/v1/sync`、`/internal/v1/sync`、after_change、recall 各 ≥20 次；分页/恢复/撤回核心场景百次级与 1/5/10 并发档；记录成功率、P50/P95/P99、SQL/连接/锁、响应大小/token、资源与恢复窗口；保留失败分母。验证：真实入口/SQL EXPLAIN/资源采样与报告。
- [x] 6.5 S1–S4 回归：真实 health/退出、S2 auth、S3 rooms/messages/read、S4 Outbox/Router/Gateway 真实链、NATS/Redis 权限负向、Realtime 无 PG、无新迁移、错误脱敏。验证：全量真实回归与最终数据库/Stream 终态。
- [x] 6.6 安全/秘密/链接与依赖失败：token 密钥/凭据不出现在日志/证据；Identity/Collaboration 停机不返回假空；不新增假通知聚合/每帧远程鉴权；对新增文件做秘密/链接扫描。验证：扫描结果与真实故障注入日志。

## 7. 文档与阶段证据

- [x] 7.1 更新 `syncwave-rust/README.md`、Realtime/Collaboration README、env 示例与阶段/验收计划：记录 S5 入口/错误/校准窗口/flake/回滚顺序、无新迁移、S6 仍未实现及外部命令。验证：链接检查通过、命令可复制执行。
- [x] 7.2 更新 AGENTS/OpenSpec context 与 S5 状态，保持“S5 已实现并自测、S6/S7 未实现、最终独立验收在 S7”的边界；不把 S5 写成最终 passed。验证：OpenSpec strict 校验与文档一致性。
- [x] 7.3 生成 `docs/engineering/evidence/p1/S5/<attempt>/` 自测报告、环境/命令/退出码、独立 DB/Stream 终态、失败分母/故障/预算/限制、文件哈希与链接/秘密扫描；最终独立验收仍留 S7。验证：报告/清单/WAL 绑定 revision、未跟踪文件、环境与 fixture。
