# openim-im-parity Phase 5：关系链 `/v1/sync` v5 真实 Gateway 验收（任务 5.7）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.7。状态：**5.7 关系片段自身双设备/重连/失败/撤销验收已完成**。本轮通过真实 Identity、Collaboration、Realtime Gateway 双节点 `/v1/sync` 验证 v5 关系页段、跨设备状态收敛、节点切换后的令牌恢复、失败不假空、会话撤销和好友/单聊/群邀请门禁一致性；无生产代码修改、无迁移。不是最终独立验收，REL-PERF-03/2MiB 规模与 UI/Electron 11.x 仍待后续。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现与覆盖

- 新增 [sync57_e2e.mjs](scripts/sync57_e2e.mjs)，由真实 Identity/Collaboration/Realtime Gateway 公共接口驱动；执行命令、启动时间、输出和退出码见 [sync57-e2e-run.log](logs/sync57-e2e-run.log)（exit 0）。
- 在真实隔离 Social Moments 栈（PostgreSQL/Redis/NATS/Identity/Collaboration/Files，非 live）上启动两个真实 Gateway（Gateway A `18081`、Gateway B `18084`）和一个指向不可用 Collaboration 的失败探测 Gateway（`18083`）：
  - 真实双设备：A1/A2（web/win32）与 B1/B2 独立登录会话；A 初始 `limit=1` 分页，A/B 两设备关系状态完全一致；
  - 真实关系状态：A-B 好友与双方私有备注（A→B `bee`，B→A `aye`，互不泄露）、A→C pending 请求、D→A pending 请求、A blocks E；重建后 `GET /v1/sync` 与 HTTP `/v1/contacts/ids`、`/blocks/ids`、incoming/outgoing pending 请求逐项一致；
  - 分页/令牌：A 初始页段经 2 页完成；跨设备复用 A1 的完整游标给 A2 返回 `400 invalid_cursor`，A2 独立完整轮次得到同一状态；
  - 断线重连：在初始轮次后真实移除 Gateway A 容器，强制改用 Gateway B 恢复 A1/A2 的已签发令牌；期间完成业务变更，恢复后两设备收敛一致；
  - 变更与门禁：A 接受 D 申请、解除 B 好友、解除 E 拉黑、拉黑 C；解除好友后直接用旧 direct room 发新消息返回 `403 friendship_required`，A 建群邀请非好友 B 也返回 `403 friendship_required`；
  - 失败不假空：篡改 A1 完整游标返回 `400 invalid_cursor` 且无 `token`/任何同步页段，随后原游标重试成功；独立 Gateway 的 Collaboration 不可达返回 `503 dependency_unavailable` 且无伪造空成功；失败后主 Gateway 的 B 同步仍成功；
  - 会话撤销/权限：注销 A1 后 A1 的 `/v1/sync` 与 `/v1/contacts/ids` 均返回 401；无 Bearer 但伪造 `x-syncwave-*` 头返回 401；有效用户 token 调用 Collaboration `/internal/v1/sync` 仍被拒绝（401）；A2 保持有效并继续同步，重新登录的新会话从零同步得到相同最终状态；
  - 跨用户隔离：B 的同步只包含 B 的关系，不包含 A 的 pending/block；A 解除 B 后 B 关系集合为空。
- 关系页段形状逐项断言：`contacts` 恰为 `created_at,remark,user_id`，`friend_requests` 恰为 `created_at,id,message,requester_id,status,target_id` 且仅 pending，`blocks` 恰为 `created_at,user_id`；没有公开资料副本或 token 字段。
- 最终状态经 [query-e2e-db.sh](scripts/query-e2e-db.sh) 读取真实 Collaboration DB 核对，结果见 [db-verification.log](logs/db-verification.log)。

## 2. 环境

- live Syncwave 容器仍为 `Exited (255)`，未重启/切换；本轮未操作 live。
- 使用并行 Social Moments 隔离栈 `syncwave-social-it`；在 `syncwave-social-it_default` 启动当前 worktree 编译产物 `syncwave-jw-sync57-gw-b` 与 `syncwave-jw-sync57-gw-fail`；Gateway A `syncwave-jw-sync57-gw-a` 由 E2E 在重连步骤主动移除。Gateway B 的宿主端口为 `18084`（容器端口 `18082`；宿主 `18082` 当时已被占用，未使用），Gateway FAIL 为 `18083`。
- 两个主 Gateway 真实 health/ready 为 200；Identity、Collaboration 真实 readiness 为 200；运行二进制 SHA-256 和容器/健康证据见 [environment.log](logs/environment.log)。服务连接配置在运行时从本地忽略 env 文件派生，证据不含 DSN、密码、token、ticket；临时 env 文件和本轮临时 Gateway 容器已清理。
- 未使用 mock 或固定成功结果；DB 核对使用真实 runtime 角色。
- 尝试补充执行当前 `sync_v5_integration` 服务级套件时，`syncwave-jw` 隔离栈已被外部进程停止（`Exited (0)`），测试因依赖 DNS 不可用失败；该日志保留为 [cargo-test-sync-v5-integration.log](logs/cargo-test-sync-v5-integration.log)，**不计入 5.7 通过证据**。本轮 5.7 通过证据全部来自真实 Social 隔离栈上的 Gateway E2E。

## 3. 验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 真实双 Gateway `/v1/sync` 关系 E2E | **exit 0**；初始双设备一致、分页、跨设备游标拒绝、Gateway A 移除后重连、失败重试、撤销与门禁全部通过 | [sync57-e2e-run.log](logs/sync57-e2e-run.log) |
| 关系同步与 HTTP 一致性 | 初始/最终 A、B 状态与 `/v1/contacts/ids`、`/blocks/ids`、incoming/outgoing pending 请求一致 | [sync57-e2e-run.log](logs/sync57-e2e-run.log) |
| 数据库终态 | A-D 好友；A 仅 block C；A-C 请求 cancelled；D-A 请求 accepted；A/B 无 pending；A-B 前好友已删除；direct/group room active；群成员 A(owner)+D(member) | [db-verification.log](logs/db-verification.log) |
| 失败/撤销/权限 | `invalid_cursor` 400、BFF 503、撤销会话/伪造头/用户 token 访问内部端点 401；其他会话和新会话成功 | [sync57-e2e-run.log](logs/sync57-e2e-run.log) |
| 真实 Gateway/隔离环境 | 两个主 Gateway + 失败探测 Gateway；真实 Identity/Collaboration/PG/Redis/NATS；live 未重启 | [environment.log](logs/environment.log)、[gateway-logs.log](logs/gateway-logs.log) |
| 证据一致性检查 | **14/14** | [sync57-evidence-check.log](logs/sync57-evidence-check.log) |
| OpenSpec | 两个 change strict valid；进度 **45/126**（remaining 81，task_id=41 done=true，5.7 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| Markdown 相对链接 | 1997 条全部存在（79 个文件） | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 清单（未提交/推送/归档/部署） | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 限制与边界

- **REL-PERF-03/2MiB 规模与性能**：本轮使用 5 个用户与少量申请/好友/黑名单验证功能分页；未构造 500 成员群/大关系 fixture，也未注入超过 2MiB 的响应，规模与 BFF 大小上限仍归 12.4。真实 Gateway 的 `sync_response_too_large` 映射未在本轮实测。
- **故障/恢复范围**：本轮真实移除了一个 Gateway 并切换到另一节点恢复令牌，也验证了独立失败探测 Gateway 的 Collaboration 不可达 503；未停止/重启主 Collaboration、Identity、PostgreSQL、Redis 或 NATS，也未执行多轮故障恢复。服务重启恢复归 12.3/6.10 等故障矩阵。
- **断线重连定义**：客户端通过令牌恢复（切换 Gateway 后使用原完整游标）成功；未执行真实浏览器的断网/重连与 WS 重订阅，不把本轮 HTTP `/v1/sync` 结果当作 Web/Electron UI 重连验收。
- **服务级补充测试 blocked**：`syncwave-jw` 隔离栈在使用前已被外部进程停止，`sync_v5_integration` 重跑因 DNS 失败 0/5；这是环境不可用，未用该结果作为通过证据。既有 6.9 `sync_v5_integration` 5/5 是历史隔离栈在当前工作树上的服务级证据，本轮新增的是真实 Gateway 与跨设备/重连/撤销验收。
- **跨服务资料展示**：本轮验证 v5 关系片段不复制公开资料、不泄题/不返回 token；关系展示通过 Identity 授权读取的端到端 UI 验收仍归 11.x/4.8，不以此处声明完成。
- **最终独立验收**：本报告是实现者自测与证据收口，不是未参与实现 Subagent 的最终独立验收；`passed` 不授权提交、推送、归档或生产部署。
- 未提交、未推送、未归档、未部署；未重启或切换 live；未使用 mock。

## 5. 主要文件

- [sync57_e2e.mjs](scripts/sync57_e2e.mjs)、[query-e2e-db.sh](scripts/query-e2e-db.sh)
- [关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)
- [程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 运行、数据库、Gateway、环境、OpenSpec、链接与清单日志见本目录 `logs/`。
