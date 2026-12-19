# Tasks

## 1. 前置与契约冻结

- [x] 1.1 核对 G2 迁移 0003/0004 与 sync v3 已交付并自测；记录工作树基线、迁移版本、G2 依赖与共享文件 owner；不修改已有迁移/不提交。
- [ ] 1.2 冻结 pin API/响应/错误与 room summary membership 字段契约，建立期望失败/契约测试；在 UI 合同增补 pin 会话行操作、排序与可访问性（引用 Web 设计 §2/§3/§5），并校验 OpenSpec。

## 2. 数据库/API

- [x] 2.1 新增 `services/collaboration/migrations/0005_conversation_pin.sql`（两列 + CHECK，无 FK/无新表），真实 PG 验证 fresh/升级/重复/约束/runtime 权限；验证不改变既有房间/消息/已读/成员数据。
- [x] 2.2 实现 `PUT /v1/rooms/{room_id}/pin`（active member、direct/group、目标态、no-op 不增版本、返回 epoch/pinned/preferences_version、错误映射）；真实 HTTP/PG 并发、非成员、已离开/移除/解散、重复测试通过。
- [x] 2.3 在房间摘要/详情与 `/v1/sync` membership 返回 pin 字段，保持 sync v3/游标语义；真实内部/外部同步、旧值/迟到版本与跨端读取测试通过。
- [x] 2.4 更新 Collaboration schema/migration/HTTP 契约测试与相关 fixture；无 pin Outbox/控制/WS 事件断言；运行真实 PG/Redis/NATS/Outbox/Router 回归和 fmt/clippy/tests。

## 3. Web/Electron 与验收

- [x] 3.1 扩展 Web 类型/Query 合并守卫：membership_epoch/acl_version/preferences_version、迟到摘要/响应排序；不建第二 store/不伪造成功。
- [x] 3.2 实现会话行置顶/取消置顶菜单、真实 pending/错误/重试、会话置顶排序（完整目录）与可访问名称/键盘/焦点/对比度；更新既有聊天/E2E 夹具。
- [x] 3.3 真实打包 Electron + 真实 Identity/Collaboration/Realtime/PG/Redis/NATS 双账号/双设备验证置顶/取消/跨端/重入重置/失败/可访问性；不用 mock/浏览器替代，按环境注记运行。
- [ ] 3.4 建立/运行受影响 SQL 的 EXPLAIN 与真实接口 1/5/10 档 ≥1000 样本 P99 证据，确认 pin 不改变既有预算门槛；保存原始记录/退出码/限制。
- [ ] 3.5 生成证据报告并交未参与实现的新独立 Agent 复核（仅 passed/failed/blocked）；证据成立前不标记 complete，不提交/推送/归档/生产部署。
