# v4 → v5 契约、测试与旧证据失效清单

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（以实际 `git rev-parse HEAD` 为准）；对应变更：[openim-im-parity](../../../../../../openspec/changes/openim-im-parity/proposal.md)，任务 1.5。

本清单记录新协议切换前的受影响契约、测试和证据，不表示任何新协议已经通过验收。当前仓库没有已产出的 v5 apply/最终验收证据；下列被替代项在产生 v5 新证据前不得作为新契约的通过依据。

## 1. 生效规则

- [design D3](../../../../../../openspec/changes/openim-im-parity/design.md) 已决定：新客户端契约使用 `syncwave.ws.v5` 与 `/v1/sync` v5；v4 WebSocket 客户端被明确拒绝，v4 同步 token 返回 `reset_required`。
- 消息主链的发送接受、Redis 序号、`toRedis → toPush/toPersist` 和异步 PostgreSQL 持久化**服务端语义**继续保留；受影响的服务器/客户端验收必须在 v5、新消息处置和实时测试夹具下重新执行，旧 v4 结果不能替代。
- 非消息能力（联系人、群、Files、Stickers、置顶等）的既有实现和证据可作为回归基线；它们若引用了 v4 协议或 v4 `/v1/sync`，相关断言同样失效，必须在 v5 下复验。旧证据不因 v5 而全部作废，但其旧协议部分的通过结论不再成立。
- 本清单不删除历史文件，不把旧任务改成完成；替换实现、测试与证据由 [tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 中的新任务负责。

## 2. 被替代的契约与验收计划

| 受影响工件 | 旧 v4 依赖 | 替代/后续任务 |
|---|---|---|
| [im-openim-message-pipeline proposal](../../../../../../openspec/changes/im-openim-message-pipeline/proposal.md) | “WebSocket 协议升级为 v4”、v4 客户端/同步兼容承诺 | 本变更 2.1–2.8、3.8、8.18 更新或替代 v4 客户端/同步部分；管道服务端语义保留 |
| [im-openim-message-pipeline design](../../../../../../openspec/changes/im-openim-message-pipeline/design.md) | D4 的 v4 协议/ACK 形状、v4 节点投递、WebSocket v4 客户端等 | 新 design D3/D4 与任务 2.x/3.x；服务端接受/序号/持久化语义不变 |
| [message-client-contract](../../../../../../openspec/changes/im-openim-message-pipeline/specs/message-client-contract/spec.md) | 整个 capability：`syncwave.ws.v4`、v4 帧与客户端恢复 | 新 v5 协议契约与新客户端任务 2.1–2.3、2.6–2.8、11.x |
| [message-delivery-pipeline](../../../../../../openspec/changes/im-openim-message-pipeline/specs/message-delivery-pipeline/spec.md) | Push/Gateway v4 消息帧场景、v4 阶段验收引用 | 服务端语义保留；v5 帧与验证由 2.3、8.18、12.10 重新执行 |
| [message-feature-integration](../../../../../../openspec/changes/im-openim-message-pipeline/specs/message-feature-integration/spec.md) | v4 `message.updated` 通知、`/v1/sync` v4 持久化游标、v4 恢复 | 语义保留但客户端/同步 v5 重验；任务 2.4–2.7、3.8、8.18 |
| [openim-message-pipeline acceptance plan](../../../../openim-message-pipeline-acceptance-plan.md) | ACC/CLIENT/PUSH/READ/MIG/REG 中 v4 WebSocket、v4 `/v1/sync`、v4 客户端相关条目（例如 ACC-01、PUSH-02、READ-05、MIG-02、CLIENT-01–04、REG-01 的协议/同步部分） | 由本变更 2.7、2.8、3.9、8.18、12.10 重新冻结并重跑；旧文件的非消息回归背景保留 |
| [im-openim-message-pipeline tasks](../../../../../../openspec/changes/im-openim-message-pipeline/tasks.md) | v4 相关任务（5.1–5.3、7.3、9.5、10.1–10.6、11.2、11.5、12.5 等） | 原 v4 任务保留历史，不标记为 v5 通过；新任务接管客户端/同步 v5 更新与重验 |

## 3. 受影响测试与实现契约

以下位置当前仍使用 v4（或把 v4 当作"错误子协议"的旧基线）；在 v5 任务完成前不得作为新客户端验收依据：

- `syncwave-rust/services/realtime/src/protocol.rs`（`WS_SUBPROTOCOL = "syncwave.ws.v4"` 与 v3/v4 协商单元测试）。
- `syncwave-rust/services/realtime/src/gateway.rs`（v4 握手/协商与拒绝用例）。
- `syncwave-web/src/shared/realtime/protocol.ts`（`WS_SUBPROTOCOL = 'syncwave.ws.v4'` 与帧严格解析）。
- `syncwave-web/electron/main.ts`（Electron Main 的 v4 子协议握手/帧转发）。
- `syncwave-web/src/features/chat/model/sync.ts`（v4 `/v1/sync`/消息恢复相关客户端路径；v5 需同步升级）。
- `syncwave-rust/tests/fixture/realtime_*.mjs`、`sync_*.mjs` 中包含 v3/v4 子协议或旧同步协议的夹具（例如 `realtime_security.mjs`、`realtime_ws_v3.mjs`、`realtime_*` 与 `sync_*` 协议/恢复脚本）。它们不得被当作 v5 协议或 v5 同步已通过的证据；新任务 2.6/2.8 必须更新或明确替换。
- `syncwave-rust/tests/fixture/openim_pipeline_smoke.mjs` 等新消息主链辅助夹具不构成 v4 协议验收；应在 v5 下重跑发送接受/序号/持久化/推送/同步路径（任务 2.7、3.9）。

## 4. 旧证据及失效范围

- [im-openim-message-pipeline baseline](../../../im-openim-message-pipeline/baseline/REPORT.md)：Apply 前基线报告，不是实现/验收通过证据；`docs/engineering/evidence/im-openim-message-pipeline/` 当前无 apply/最终验收证据。
- [wechat-im-parity final 20261217 final](../../../wechat-im-parity/final/20261217-final/REPORT.md)：旧消息主链/旧客户端阶段的有限范围最终验收，包含旧消息链和 sync v4 相关覆盖；不构成 OpenIM 新消息主链、v5 客户端或本程序任何 capability 的通过证据。其非消息能力范围只作为既有回归基线。
- `docs/engineering/evidence/wechat-im-parity/verification/`、旧 S4/S5/S6 及旧消息 Outbox/单 Router 证据属于旧协议/旧消息链阶段，不能替代 v5 新证据；涉及非消息能力的部分按本程序阶段验收计划重跑。
- `docs/engineering/evidence/im-openim-message-pipeline/baseline/` 中的备份/数据基线可用于历史对账，但不能替代本变更任务 1.3 完成的当前基线与备份（见 [BASELINE-BACKUP.md](BASELINE-BACKUP.md)）；真实迁移/回滚边界仍须按任务 12.7 验证。

## 5. 需要重新建立的证据

- v5 协议与 `/v1/sync` v5：任务 2.6–2.8、3.9、8.18、12.10。
- v5 下的消息主链接受/序号/推送/持久化/读穿及客户端恢复：任务 2.7、3.8、3.9、12.10。
- 受影响非消息能力的 v5 回归：各 capability 验收与 12.x。
- 最终独立验收：任务 12.11；结论只能是 `passed/failed/blocked`，不得引用本清单中被替代的 v4 结果作为通过依据。

## 6. 校验记录

- 本变更的规划工件以 `openspec validate openim-im-parity --strict` 校验（本清单不改变规格；校验结果登记在 [Phase 0 报告](REPORT.md)）。
