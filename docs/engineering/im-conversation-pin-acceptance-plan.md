# 会话置顶验收计划（im-conversation-pin）

日期：2026-12-16；适用：[im-conversation-pin](../../openspec/changes/im-conversation-pin/proposal.md)；状态：Apply 前验收草案，结果与证据在实现/集成/独立验收后填写。

依据：[验收标准](acceptance-standard.md)、[开发规范](development-standards.md)、[G2 验收计划](g2-contacts-groups-acceptance-plan.md)、[pin 设计](../../openspec/changes/im-conversation-pin/design.md)、[pin UI 合同](conversation-pin-ui-design-contract.md)、[会话状态调研](../refactor/wechat-im-parity/research/03-conversation-actions.md) 与 [Lead 裁决](../refactor/wechat-im-parity/phase-1-decisions.md)。

## 1. 范围

验证每个 active 成员的会话置顶持久化、跨设备同步、版本合并、客户端排序与真实 UI；不验证 DND/通知、置顶消息、文件/图片/表情、群头像、pin 数量上限、服务端按置顶排序新游标、通用偏好框架或生产部署。最终仅可给出 `passed`/`failed`/`blocked`，任一必需项失败/阻塞不被其他通过项抵消；最终由未参与实现的新独立 Agent 在集成 revision 上复核。

## 2. 前置

1. `g2-contacts-groups` 已实现并交付 sync v3/rooms/membership 语义；`im-no-foreign-keys` 保持 FK=0；pin 迁移为 Collaboration `0005_conversation_pin.sql`，不改 0001–0004。
2. 真实 PostgreSQL/Redis/NATS/Identity/Collaboration/Realtime 与真实打包 Electron 可运行；Electron 按环境注记从普通 ACL 临时路径运行并保持 sandbox，不能用 `--no-sandbox`/浏览器 fixture/mock。
3. 冻结 pin API/字段/错误、UI 合同和 Query 合并规则；记录 revision、工作树指纹、迁移版本、环境/端口与共享文件 ownership。

## 3. 证据与预算

- 证据目录：`docs/engineering/evidence/wechat-im-parity/pin/<attempt>/`；保存 revision、环境、fixture、命令/退出码、原始日志、独立 PG 断言、UI 截图/对比度/键盘记录与限制（不含 token/密码/DSN）。
- 每个新增/受影响运行时 SQL 保存真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；点更新/读取目标 P99 ≤5ms（代表性数据）；pin 新接口按 JSON 门槛 P99 <100ms、核心 ≤50ms；真实接口 1/5/10 档每档 ≥1000 有效样本，p50/p95/p99/失败分母/资源原样记录。
- 真实迁移 fresh/升级/重复、schema/constraint/runtime 权限、真实 HTTP/同步/WS（pin 无新帧；WS 仍 v2）、真实 Electron 双账号/双设备。

## 4. 核心矩阵

| 场景 | 必须证据 |
| --- | --- |
| 迁移/约束 | `0005` fresh/升级/重复通过；`pinned`/`preferences_version` 默认正确；CHECK、无 FK/UUID、runtime/migrator 权限、既有数据未改写 |
| 设置/取消 | active member 对 active direct/group 置顶/取消成功；重复目标值幂等且版本不增；实际变化版本单调递增；响应含 epoch/pinned/preferences_version |
| 无权限/失效 | 非成员、已退出、被移除、不存在、disbanded 房间返回真实错误且零修改；不泄露无关房间/用户 |
| 跨设备同步 | 写后在另一设备完整 sync v3 后看到相同 pin/version；重连/reset 后收敛；不新增 WS 帧或 pin 事件 |
| 重入/旧版本 | 离开后重入新 epoch 默认 false/version=1；旧 epoch/旧 preferences_version 的迟到摘要不覆盖新状态；客户端合并有测试 |
| 排序 | 完整目录 pinned DESC，再按既有活动时间/ID；未置顶保持既有顺序；`GET /v1/rooms` 游标/服务端顺序不变；不丢未读/草稿/待发 |
| 失败/待确认 | 网络/权限/409/依赖失败显示真实错误、保留旧状态、允许显式刷新/重试；无自动旧版本重试；不本地假装成功 |
| UI/无障碍 | 菜单键鼠可操作、Escape/焦点归还、aria 名称/状态文本、44px、对比度 ≥4.5:1、reduced-motion、390px/960×640/1280×800/1440×900 无横向溢出、真实截图/控制台无 CSP 错误 |
| 回归 | 原有聊天/消息/已读/未读/撤回/待发/长历史/重连/账号切换/标题栏/安全边界全部保持通过；置顶不改变消息/权限/群状态 |

## 5. 故障/边界/性能

- 真实 Collaboration 重启/响应丢失、Realtime BFF 不可用/重连、Redis/NATS 故障与恢复、sync token reset、pin 与移出/解除/解散竞争；验证已提交状态、失败不假成功、权限 fail-closed。
- 代表性种子的 pin 点更新、房间摘要/目录、同步页与成员/状态相关查询 EXPLAIN；若发现缺少索引或计划不佳，需在实现中修复并重跑（不改变已冻结 pin 语义）。
- 最终独立 Agent 重跑关键子集、独立连接检查 DB/接口/UI 终态、复核所有失败分母/原始证据后签署结论。结论不自动授权提交/推送/归档/生产。

## 6. 退出条件

- [ ] 前置 G2 与无外键基线成立、pin 迁移/API/同步/UI 合同冻结并实现；无未批准跨服务契约偏差。
- [ ] 第 4/5 节全部必需项在最终 revision 上有真实证据；SQL EXPLAIN/P99 达标或明确记录未达标并失败，不以其他通过项抵消。
- [ ] UI/无障碍/真实 Electron、真实 PostgreSQL/Redis/NATS、账号隔离、版本合并/失败恢复通过。
- [ ] 证据无秘密、索引/约束差异已知、旧证据失效条件记录；独立验收给出 `passed/failed/blocked`。
