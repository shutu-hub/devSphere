# openim-im-parity Phase 6：真实群组端到端（任务 6.10）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.10。状态：**6.10 真实群组端到端已执行并通过**。本轮在隔离真实 PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Files/Social 栈与真实 `collaboration-msgtransfer`/`collaboration-msgpersist`/`realtime-push`/`realtime-gateway` 上完成创建→邀请/申请审批→角色/禁言→头像文件→群消息/推送→历史持久化→踢出/退出→转让→解散，并核对数据库终态；无生产代码修改、无迁移。不是最终独立验收，2.4/2.5 其余最终同步集合、5.7 自身验收、Web/Electron 全量 v5 迁移、群 UI 与最终独立验收仍未完成。

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现与覆盖

- 新增真实端到端脚本 [group_e2e.mjs](scripts/group_e2e.mjs)，通过真实公共 Identity/Collaboration/Files/Gateway 接口执行全流程；本轮执行命令为 `node syncwave-rust/.tmp-e2e-group/group_e2e.mjs`（exit 0，同内容脚本副本保存在 [group_e2e.mjs](scripts/group_e2e.mjs)），运行输出见 [group-e2e-run.log](logs/group-e2e-run.log)。
- 单群流程覆盖：
  - **创建**：owner 与初始成员先通过真实联系人端点建立好友关系；owner 以真实 Files 上传头像（`room_avatar`、69 字节 PNG），创建 group 并得到 `avatar_file_id`、`acl_version=1`。
  - **邀请审批**：普通成员在 `need_verification=1` 下邀请好友，返回 `202` pending invite（`join_source=invite`）；owner 审批后成员加入。
  - **申请审批**：非好友用户自助申请，返回 `201` pending request（`join_source=request`）；owner 审批后成员加入。
  - **角色/禁言**：owner 将普通成员升为 `admin`；对申请人设置禁言，禁言成员发送返回 `403 muted`；最终权限数据与事件另行核对。
  - **消息/推送/文件**：目标成员通过 Identity 真实票据连接 Gateway WebSocket（协商 `syncwave.ws.v5`）；owner 通过 Collaboration HTTP 发送文本群消息；真实 `collaboration-msgtransfer`、`collaboration-msgpersist`、`realtime-push`、Gateway 处理后，客户端收到 `message.created`（`version=5`、`room_seq=1`）；随后通过历史接口读到持久消息；成员调用 Collaboration `/v1/file-grants` 得到 `room_avatar` grant，并通过 Files 实际读取头像文件（200）。
  - **离开/踢出/转让/解散**：owner 踢出申请人、初始成员自行退出，二者后再发送均返回 `403 not_room_member`；owner 将所有权转让给保留成员（summary `member_count=2`）；新 owner 解散群，之后读取与发送均返回 `403 not_room_member`。
- 生产代码、数据库 schema 与迁移均未修改；本轮未发现产品缺陷。
- 调试说明：首轮脚本调用联系人端点时误用了 Identity 根地址，得到 404；修正为 Collaboration 根地址后重跑成功。该失败发生在任何联系人/群写入之前；首轮创建的 4 个仅身份 fixture 无关系/群数据，未删除。最终成功运行 fixture 见本报告及数据库证据。证据保留的是最终成功的完整运行日志。

## 2. 环境

- live Syncwave 容器仍为 `Exited (255)`（14 个），本轮未重启、未切换 live。
- 使用此前并行的隔离 Social Moments 栈（项目 `syncwave-social-it`，非 live）及其真实 PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Files/Social；在 `syncwave-social-it_default` 网络上额外启动当前 worktree 编译产物：
  - `syncwave-jw-group-e2e-seq`（`collaboration-msgtransfer`）
  - `syncwave-jw-group-e2e-persist`（`collaboration-msgpersist`）
  - `syncwave-jw-group-e2e-push`（`realtime-push`）
  - `syncwave-jw-group-e2e-gateway`（`realtime-gateway`，宿主 `127.0.0.1:18080`）
- 工作器分别拥有 16 个消息分片（seq/persist 启动日志 `shard_start=0, shard_end=16, shards=16`；push 逐分片取得所有权并启动协议版本 5）。Gateway 真实 health 为 200；Identity/Collaboration/Files 真实 health 也均为 200。
- 服务连接配置从本地忽略 env 文件在运行时派生到临时文件，证据不包含 DSN、密码、服务 token、ticket 或 access token；临时 env 文件在证据收集后删除。当前运行二进制来自共享 target volume `syncwave-s1-target`，SHA-256 与镜像见 [environment.log](logs/environment.log)。
- 未使用 mock、内存替身或固定成功结果；数据库查询使用真实 runtime 角色读取 Collaboration/Files 库。

## 3. 验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 真实群 E2E（Node 脚本） | **exit 0**：创建/头像/邀请审批/申请审批/角色/禁言/WS v5/消息/推送/历史/文件 grant 读取/踢出/退出/转让/解散全部步骤 | [group-e2e-run.log](logs/group-e2e-run.log) |
| 数据库终态核对 | room `disbanded`、`acl_version=9`、`last_seq=1`；active members 0；join requests 均 accepted；messages/search_tasks/room_events 各 1；Outbox 8 条（含 `file.reference.confirmed`、`file.scope.released`）；Files 头像 ready 且引用释放 | [db-verification.log](logs/db-verification.log) |
| 真实 worker/Gateway 证据 | seq/persist worker 启动；push 启动（协议 5、16 分片）；Gateway 启动；push 指标 `events_processed=1`、`target_connections=1`、`node_publishes=1`，无 poison/DLQ | [group-e2e-workers.log](logs/group-e2e-workers.log) |
| 隔离环境与二进制 | 隔离 Social 栈、当前 worktree 二进制 SHA-256、live 未重启、服务 readiness | [environment.log](logs/environment.log) |
| 证据一致性检查 | **11/11** | [group-e2e-evidence-check.log](logs/group-e2e-evidence-check.log) |
| 既有群回归 | 完整 `group_management_integration` **20/20**（当前最终源，任务 6.11 已执行；本轮未改生产代码） | [任务 6.11 REPORT](../20261218-groups-negative/REPORT.md) |
| OpenSpec | 两个 change strict valid；进度 **44/126**（remaining 82，task_id=52 done=true，6.10 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| Markdown 相对链接 | 1953 条全部存在（78 个文件） | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 清单（未提交/推送/归档/部署） | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 限制与边界

- 本轮使用已经存在的隔离 Social Moments 栈，未从空卷重新构建或重启该栈；该栈的生命周期由并行 Social Apply 持有。E2E 证明的是该隔离真实栈上的实际行为，不是 live/production 行为。
- 端到端使用一个真实 Gateway、一个在线接收成员和一个持久文本群消息；未覆盖多 Gateway/多接收者 fanout、断线重连、强制下线、慢客户端、故障注入、性能预算或群 UI。这些分别属于 2.8/6.10 相关最后验收、11.x/12.3/12.4，不能以本轮结果冒充。
- `group_management_integration` 20/20 是任务 6.11 当前证据，不在 6.10 中重复执行；本轮没有修改生产代码，因此不重跑整套 Rust 测试。Node E2E 使用文件的真实上传、grant 与读取；未覆盖群头像替代/清除或文件消息附件，这些在其他 Files 用例范围。
- 本轮保留 E2E 产生的 Identity 用户、好友关系、已解散群、已接受申请、消息、搜索任务、Outbox 与 Files 记录；群已解散，Files 头像对象引用数 0。无 live 数据操作。
- 2.4/2.5 其余最终同步集合、5.7 关系片段自身验收、Web/Electron 全量 v5 迁移、群 UI（11.6/11.13/11.15）、真实 Gateway 断线重连全链路与最终独立验收仍未完成；旧版本/旧证据清理仍由对应最终化任务处理。
- 未提交、未推送、未归档、未部署；未重启或切换 live。临时 worker/Gateway 容器在证据收集后移除，未触碰隔离 Social 栈的服务容器或其他并行会话改动。

## 5. 主要文件

- [group_e2e.mjs](scripts/group_e2e.mjs)、[query-e2e-db.sh](scripts/query-e2e-db.sh)
- [群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)
- [程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 运行、数据库、worker、环境、OpenSpec、链接与清单日志见本目录 `logs/`。
