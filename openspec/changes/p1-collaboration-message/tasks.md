# Tasks

## 1. Collaboration 配置、真实 Identity 客户端与路由边界

- [x] 1.1 在 `services/collaboration` 增加必填 `SYNCWAVE_IDENTITY_INTERNAL_URL`、`SYNCWAVE_IDENTITY_SERVICE_TOKEN`、`SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN` 的严格校验（URL 根路径/无 userinfo/query/fragment、token ≥32 可见 ASCII、本服务两 token 不相等），缺失/非法时安全非零失败；更新 `deploy/config/collaboration.env.example` 与已忽略本地 env，不打印 token/URL 凭据。
- [x] 1.2 使用真实 `reqwest` 实现 Identity 内部客户端（无自动重试、无重定向、deadline、响应大小上限、服务 token 不记录）：`POST /internal/v1/auth/sessions/verify` 与 `POST /internal/v1/users/batch`；验证 401/5xx/网络失败的安全映射、batch 100 分块/去重/缺失检测，禁止读取 Identity 数据库或使用内存用户替身。
- [x] 1.3 使用 platform `server::run_with` 装配 Collaboration 业务 Router；实现外部 access 认证中间件、内部 Realtime service caller 允许列表/错误 envelope/64 KiB 体限/严格 JSON/404/405；确认 S1 health/metrics/退出合同未改变，不新增数据库迁移。

## 2. 真实房间与成员业务

- [x] 2.1 实现 `POST /v1/rooms`：direct 的 peer 存在性/非本人校验、无序 pair 唯一与真实事务 advisory lock，重复返回同一房间且无副作用；group 名称/成员存在性/唯一性/总数≤500 校验，创建者为 owner；原子写房间、成员、`room.added` 控制事件/计数器与 `room.created` Outbox。
- [x] 2.2 实现 direct 成员不可变与 group owner/member 权限；成员添加/移除/退出使用房间锁、active membership、历史最大 epoch+1、join_seq/last_read_seq 初始化、500 active 上限、`expected_epoch` 冲突、owner 边界和 direct 拒绝；成员变更原子递增 `acl_version` 并写 `room.member.changed`、目标控制事件。
- [x] 2.3 实现群成员禁言 `PATCH /v1/rooms/{room_id}/members/{user_id}`（仅 owner/group、校验 epoch、禁言 owner 拒绝、只改 `muted_until`、清除/到期语义），不删除历史；补成功/拒绝/陈旧 epoch/非 owner/direct/上限测试。
- [x] 2.4 实现 `GET /v1/rooms` 与 `GET /v1/rooms/{room_id}` 的 active 成员列表、稳定倒序/游标、默认50/上限100、当前 membership 字段、`has_unread`、最近可见消息（按 `room_seq > join_seq`）和详情 active 成员数；实现 `GET .../members` 稳定 user_id 顺序/游标/分页；非成员拒绝；越界/篡改游标安全错误。

## 3. 消息、可见历史与已读事务

- [x] 3.1 实现 `text/plain`/UTF-8 ≤8192 字节与 `client_msg_id` 校验、请求指纹 SHA-256；实现外部 `POST /v1/rooms/{room_id}/messages` 的房间行锁事务、`room_seq`/`last_change_seq` 分配、message/room_events/outbox 同事务、发送者 last_read_seq 自动推进、last_activity 更新及提交后最小 ACK。
- [x] 3.2 实现同 `(room_id,sender_id,client_msg_id)` 同指纹返回原 ACK、不同指纹 409；原 ACK 不因后续移除/禁言失效，但新 key 必须复验 active 成员与 `muted_until > now()`；房间锁串行化同房间并发发送、无重复/跳号/半成品或重复 Outbox。
- [x] 3.3 实现 `GET /v1/rooms/{room_id}/messages`：active 成员、`room_seq > join_seq`、`before_seq`/`after_seq` 互斥/互斥参数、升序分页、`next_before_seq`/`next_after_seq`/`has_more`、默认50/最大100、`after_change` 明确 400；移除/重入/非成员拒绝和陈旧摘要不复活历史。
- [x] 3.4 实现 `PUT /v1/rooms/{room_id}/read`（以及内部已读）：房间行锁/active membership、`[current,rooms.last_seq]` 范围、单调/越界稳定 409、相等无副作用；与发送/移除并发不产生未提交推进或覆盖。
- [x] 3.5 实现内部 `POST /internal/v1/rooms/{room_id}/messages` 与 `PUT /internal/v1/rooms/{room_id}/read`，复用同一业务事务/权限/幂等/可见性语义，只接受 Realtime caller；验证普通 access/缺失/错误服务 token 与伪造 caller 头拒绝。

## 4. 真实测试、并发与失败基线

- [x] 4.1 编写并保留实现前/缺陷 fixture 的真实失败基线：例如陈旧 epoch 未拒绝、同 key 重复写消息/日志/Outbox、发送/成员变更不是原子事务、非成员/禁言成员可新发、已读倒退/越界可写等；证明关键断言能非零失败，再修复同场景通过。
- [x] 4.2 使用真实 PostgreSQL runtime 与真实 Identity 服务完成房间/成员/身份集成测试：创建 direct/group、pair 并发唯一、成员存在性、身份伪造头、Identity 停机 503、S1 配置缺失失败、群成员上限、控制事件/计数器/Outbox 原子终态。
- [x] 4.3 完成消息/事务/并发真实验证：同 key 同/异内容、1/5/10 档同 key 并发、不同 key 连续序号、发送与移除/禁言竞争、失败回滚无半成品、Outbox/room_events 各一次；独立 SQL 连接核对权威行/版本/计数，不用 mock。
- [x] 4.4 完成历史/已读/epoch 真实验证：加入前不可见、移除后拒绝、重入只读新 join_seq、分页与排序、before/after 互斥、after_change 拒绝、已读单调/越界/并发、成员陈旧 epoch 移除/禁言拒绝；验证跨库/角色隔离和 S1 health/优雅退出/真实依赖回归。

## 5. 预算、文档与阶段证据

- [x] 5.1 执行并保存真实接口预算：每个公开接口至少20次正式调用；消息/成员/已读核心场景按百次级真实复验；同 key/房间序号/成员变更按1/5/10并发档；记录成功/失败分类、P50/P95/P99、分母、数据库终态与必要资源/锁观测，不把失败/超时/取消剔除。
- [x] 5.2 更新 `syncwave-rust/README.md`、Collaboration 服务 README、config/env 示例、真实测试/回归命令与阶段计划状态；明确 S3 API/内置认证/Outbox源事件/未实现 S4-S6 边界，不修改 S1/P1-F/S2 历史证据。
- [x] 5.3 生成 `docs/engineering/evidence/p1/S3/<attempt>/` 报告与文件哈希清单：绑定 revision/未跟踪文件/环境/端口/fixture/命令/退出码/权威 DB 行/失败分母/限制；运行 OpenSpec strict 校验、文档链接检查、秘密扫描，未完成项保持未勾选/不被写成 passed；最终独立验收仍留 S7。
