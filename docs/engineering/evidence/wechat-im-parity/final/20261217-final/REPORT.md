# Syncwave 微信式基础 IM — 最终独立验收报告

日期：2026-12-17（UTC 10:36 起）；执行者：`final-acceptance`（独立验收 Subagent，未参与本程序实现、设计实现或实现者自测组织）；工作区：`C:\Project\开发项目\devSphere`，分支 `refactor`；验收范围依据 [Lead 最终验收计划](../../../../wechat-im-parity-acceptance-plan.md) 与 [微信式基础 IM 执行计划](../../../../../refactor/wechat-im-parity-plan.md)。

## 0. 结论

**`passed` — 仅限 Lead 最终裁决的本程序范围。**

- 范围内的功能/真实依赖链路/真实 Electron/群聊参考布局/真实 500 成员结构、SQL 与核心接口 A 类性能、类 C 后台查询、v4 2MiB 最坏页、两轮故障恢复证据（审计复用）以及本轮独立重跑均未发现必需的 `failed` 或未获豁免的 `blocked` 项；本轮独立重跑包括 103 项真实 HTTP/WS 检查、6 组真实打包 Electron E2E、Web 88 个单测、数据库/迁移/授权/权限不变量核对、真实故障停启抽查、直接 NATS/Redis/MinIO 核对与秘密扫描。
- **不宣称**以下未验证项通过：旧 UUID 库拒绝（waived，旧库已销毁）、旧 S7/P1 最终验收（不在本程序执行）、100k Files GC worker 短宽限/隔离实例吞吐与资源、Snowflake 生成器 1/5/10×100k 微基准与 ID 负向基线、最终 revision 上完整 S4 WS/DLQ/poison/在途故障 fixture 全量重跑。它们逐项列于 §5，均按 Lead 裁决作为**未验证限制**，不阻塞当前程序范围签字。
- **不宣称** G2 单热房间 B 类满足核心 P99 ≤50ms：最终窗口真实结果为 `messages.send@5 53.874ms / @10 76.261ms`、`invite@10 92.480ms`（`<100ms` 硬门槛仍满足，9000/9000 有效、0 HTTP 失败），已按 Lead 裁决单列为容量限制（§5.3）。
- 本轮只写本目录：未修改产品代码、测试、构建、OpenSpec、AGENTS、既有证据或其它 owner 文档；未提交/推送/归档/部署；未把任何目标标记为完成；未清理任何测试数据。**pass 不等于提交/合并/归档/生产授权。**

## 1. 独立性与执行方式

- 本 Agent 在接收任务前未参与 Syncwave 的实现、设计实现、owner 自测或 verify-performance 工作；本轮所有命令均是独立发起，而不是仅复述报告。
- 未构建任何二进制；未向共享 Rust target 卷写入（仅只读执行 `/target/debug/*` 与容器内 `/proc/1/exe` 校验）。仅操作项目自有 `syncwave-s1-*` 容器；为故障抽查只停止/启动了项目自有 PostgreSQL 容器并已恢复。未触碰同一 Docker 中其它项目的 11 个容器/端口/卷，未使用 19000/19001。
- 所有真实检查使用真实 PostgreSQL/Redis/NATS JetStream/MinIO/Identity/Collaboration/Files/Realtime Gateway A/B/Router/Outbox；未使用 mock、SQLite、内存替身、固定成功 HTTP 或跳过断言。未打印密码/token/grant/DSN/票据；扫描脚本只在内存读取本地 env 值。
- 产物：本报告、`logs/`（原始输出）、`scripts/`（可复现命令与 SQL）、`source-manifest.sha256`、`source-manifest-meta.json`、`acceptance-files.sha256`（本目录完整性清单）。

## 2. 最终 revision、工作树与环境绑定

| 项 | 最终事实 |
|---|---|
| Git | 分支 `refactor`；HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（Java 基线提交）。最终工作为未提交状态：`M .gitignore`（仅新增 `/research/repos/` 忽略项）+ 7 个未跟踪顶层条目（`.agents/`、`AGENTS.md`、`docs/`、`openspec/`、`rust_reconstruction_design.md`、`syncwave-rust/`、`syncwave-web/`）。 |
| 工作树清单 | [source-manifest.sha256](source-manifest.sha256)：2,217 个非忽略文件、69,391,161 字节（含唯一已跟踪改动 `.gitignore`；覆盖全部 owner 证据与源码）。清单 SHA-256：`0244ddf9447141d0d28305c22b41f9dd82c65daf008e99352e35bc26e6482fd4`。清单排除本验收尝试目录（由 `acceptance-files.sha256` 覆盖）、git 忽略的 `.env`/`*.local.env`、`node_modules`、`target`、`dist`、`release`、`test-results`。 |
| 工具链 | Windows 10.0.26300.0；Node v24.24.0；pnpm 10.10.0；Electron 45.7.0（`package.json`）；WSL2 Ubuntu-22.04 / 内核 6.18.33.2；Docker 29.8.1；Compose v5.5.1；项目固定 Rust 镜像 1.93.0、PostgreSQL 17、Redis 7、NATS 2.11、MinIO 固定 digest。 |
| 容器/端口 | 12 个 `syncwave-s1-*` 容器运行；端口 17001–17005（app 健康）、25432/26379/24222/29000–29001（PG/Redis/NATS/MinIO）；项目网络 `syncwave-s1-20261215_default`；同名项目卷。终态 17001–17005 全部 `/health/ready`=200，其它项目 11 个容器未触碰（[env-capture](logs/env-capture.txt)、[final-state](logs/final-state.txt)）。 |
| 运行 exe 绑定 | 8 个 app 容器的 `/proc/1/exe` 均指向 `/target/debug/<bin>`（无 `(deleted)`），`/proc/1/exe` SHA-256 与同容器 `/target/debug/<bin>` SHA-256 完全一致，且与 Lead `final-freeze/20261217-01` 记录一致：identity `e00d96db…`、collaboration `e9c333e4…`、outbox `19be2417…`、files `55d4b8b4…`、files-worker `a350fc94…`、router `eef73d58…`、gateway A/B `2b551468…`。冻结后无 Rust 源文件（含 `.rs`/`.sql`/Cargo 清单）晚于 2026-12-17T08:40Z 构建；因此 exe 绑定到未变的最终 Rust 源码。 |
| Web 最终包 | `release/win-unpacked/同频.exe` 与临时普通 ACL 路径运行包 `%TEMP%\syncwave-im-group-layout-web\同频.exe` 均为 SHA-256 `47343d12379e2496a0a25e50281154d907bbfd86f7bce079ba2fd895ca36d0b4`；`resources/app.asar` 均为 `2feb00fa7f87d46f9bfd5d8a67d777e7f6c93a4c3064d7643bbe1d7be46bd833`。asar 内 `index.html`、css、js、`dist-electron/main.cjs`、`preload.cjs` 与当前 `dist`/`dist-electron` SHA-256 逐一相等；布局源码 manifest 18 项对当前源码 0 失配、asar 含当前布局源码构建产物。E2E 均启动普通 ACL 临时路径包并保持 sandbox（测试未传 `--no-sandbox`）。 |
| 迁移与 schema | 活库 `_sqlx_migrations`：Identity 1–2、Collaboration 1–7、Files 1，全部 `success=true`；10 个迁移 SQL 文件的 SHA-384 与活库 `checksum` **10/10 匹配**（[migration-checksum-binding](logs/migration-checksum-binding.txt)）。三库 FK=0、UUID 列=0。约束/索引/部分唯一索引、表 owner=migrator、runtime 角色非超级且无 CREATEDB/CREATEROLE、非 migrator 成员；runtime 对自有表 SELECT/INSERT/UPDATE/DELETE，无 TRUNCATE、无 schema CREATE、无库 CREATE。 |
| 数据/不变量 | 抽检孤儿 0、group 恰一 active owner、disbanded 无 active 成员、active 成员无重复、direct pair 不变量、favorites 墓碑/活跃形状、outbox 状态与事件白名单等全部通过（[db-collaboration](logs/db-collaboration.txt)、[db-files](logs/db-files.txt)、[db-identity](logs/db-identity.txt)）。终态 Collaboration rooms=9007、messages=80128、outbox total=206436、pending=0、failed=0；Files=104075、file_references=3378、ref 全确认、无孤儿；Identity users=4624。outbox 事件仅 `message.created|updated`、`room.created`、`room.member.changed`、`file.reference.confirmed|released`、`file.scope.released`，全部 `schema_version=2`。favorites 140 行（125 活跃、15 墓碑），无形状异常。 |
| OpenSpec | `openspec` 1.13.1 对 `g2-contacts-groups`、`im-conversation-pin`、`im-files`、`im-stickers`、`im-group-chat-layout`、`bigint-snowflake-ids`、`im-no-foreign-keys` 全部 `validate --strict` exit 0。 |
| 终态观察 | 无 Electron/测试 runner 残留；12 个项目容器 running，5 个健康端点 200；测试期间创建的测试数据与 6 个 `files.state='uploading'` 行保留，未清理（§5）。 |

**revision 识别说明**：全部实现文档/源码/测试/证据均在未提交、未跟踪工作树中，无法用 Git commit 表示最终 revision；本报告以“工作树 SHA-256 清单 + 冻结运行 exe 哈希 + 未变源码 + Web 包哈希 + 活库迁移 checksum”共同绑定。这符合 Lead 的未提交工作树事实，但交付前若需提交，仍必须另行获得授权。

## 3. 本轮独立执行的真实检查（结果）

### 3.1 真实 HTTP/WS 端到端探针（独立编写，真实服务）

脚本 [independent_live_probe.mjs](scripts/independent_live_probe.mjs)，临时新账号 A/B/C，真实 Identity/Collaboration/Files/MinIO/Realtime BFF/Gateway：

- **重跑：103/103 通过，exit 0**（[rerun JSON](logs/independent-live-probe-rerun.json)）；PostgreSQL 停启后再次 **103/103，exit 0**（[post-fault JSON](logs/independent-live-probe-post-fault.json)）。
- **首次运行 102/103，exit 1**：唯一失败是 `ws.v3.second_gateway.ready`；该次失败探针附带的诊断字段不完整（仅记录 `open:false`），且 Node 因 WS 句柄未退出而被取消。随后独立 `ws_recheck` 对 17003/17004 各复测 2 次、共 **4/4** 收到 `connection.ready` version=3（exit 0，[ws-recheck](logs/ws-recheck.json)）；完整重跑 103/103；不构成产品缺陷证据，保留为未复现的验证客户端/瞬态观察（§5.2）。
- 覆盖并通过：注册/登录与 token 格式；无好友 direct/group 门禁 `friendship_required`；申请/接受；私有备注经 v4 sync 正确；direct 建房/幂等；发送幂等同键同 ACK、同键异内容 409；pin 设置/幂等/非成员拒绝/同步字段；真实 Files 上传（1×1 RGB PNG）；图片消息；message 上下文 grant 的 30s TTL、iss/aud/sub/fid 绑定、无 grant 读取拒绝、错误用户使用 grant 拒绝、字节 SHA 一致；非发送者撤回 403、发送者撤回成功、撤回后新 grant 拒绝、历史墓碑；sticker 上传/发送；收藏来源添加、本人上传添加、普通图片收藏拒绝（带/不带 source 均拒绝）；v4 sync `sticker_favorites` 仅 2 字段完整页；`sticker_favorite` grant/内容字节一致；非 owner 用活跃收藏发送 sticker 成功；取消收藏后新 grant 为空、新键发送 4xx、同键旧 ACK 仍返回；群创建、非好友邀请 403、好友邀请、成员 epoch、非 owner 任免 403、owner 任免、管理员禁言/owner 解除、禁言发送 403、全员禁言权限与成员拦截/管理员豁免、资料版本+1、群头像上传/PATCH/成员 grant/字节一致、群主转让/旧 owner 失权、解散 204/读取拒绝/头像 grant 拒绝/sync 排除；拉黑 204/隐私（被拉黑方看不到 block）/新消息双方向 403/历史可读/被拉黑方申请通用 403；解禁后重新加好友可发；解除好友后新消息 403/历史可读；v4 sync BFF A/B；旧 v3 token `409 reset_required`；非法 limit 400；未认证/坏 token 401；内部端点拒绝用户 token；WS ticket 缺失/旧 v2 子协议在消费前 400 `unsupported_protocol`、同票随后 v3 成功、v3 ready version=3、已消费票复用 401、Gateway B ready=3。
- **未做**：本探针不替代完整 Electron UI 回归、性能 1/5/10 负载或完整 S4 故障 fixture；其结果与本轮其它检查一起构成范围结论。

### 3.2 真实打包 Electron E2E（最终包，真实 v4 服务）

全部用 `SYNCWAVE_TEST_EXECUTABLE=%TEMP%\syncwave-im-group-layout-web\同频.exe`、Windows Node v24.24.0、真实 live 服务，exit 0：

| 测试 | 结果 |
|---|---|
| [chat-group-layout.e2e.mjs](../../../../../../syncwave-web/tests/chat-group-layout.e2e.mjs)（[log](logs/electron-group-layout-e2e.log)） | 1/1，25.2s：常驻侧栏、真实成员搜索/添加/移出、角色/禁言/转让菜单、群资料/头像、窄屏 Sheet、权限与对比度/44px/焦点、无 console/page error |
| [chat-stickers.e2e.mjs](../../../../../../syncwave-web/tests/chat-stickers.e2e.mjs)（[log](logs/electron-stickers-e2e.log)） | 1/1，15.8s：v4 收藏、来源/自上传添加、收藏发送、最近使用、账号隔离、真实 Files grant |
| [chat-pin.e2e.mjs](../../../../../../syncwave-web/tests/chat-pin.e2e.mjs)（[log](logs/electron-pin-e2e.log)） | 3/3，32.7s：pin 排序/取消、选择与草稿保留、跨设备同步、重入 epoch、失败与迟到 sync 不覆盖 |
| [chat.e2e.mjs](../../../../../../syncwave-web/tests/chat.e2e.mjs)（[log](logs/electron-chat-e2e.log)） | 1/1，20.8s：真实好友→direct/群、群信息/成员/消息/登出核心回归 |
| [chat-group-layout-management.e2e.mjs](../../../../../../syncwave-web/tests/chat-group-layout-management.e2e.mjs)（[log](logs/electron-group-layout-management-e2e.log)） | 1/1，23.8s：真实 admin 添加/移除/禁言、owner 资料/头像/全员禁言/转让/解散 |
| [chat-files.e2e.mjs](../../../../../../syncwave-web/tests/chat-files.e2e.mjs) + [chat-files-faults.e2e.mjs](../../../../../../syncwave-web/tests/chat-files-faults.e2e.mjs)（[log](logs/electron-files-e2e.log)） | 2/2，31.3s：真实附件/图片/文件/sticker、预览/保存、撤回、群头像、成员只读；真实 Files 503 失败/重试、文字仍可用 |

未从最终包观察到 console/page error。未在 Electron 内新增 `--no-sandbox`；E2E 中仅使用既有测试 harness 对原生文件对话框做受控替换（owner 报告已列明），未替换 Files 业务/权限/字节。

### 3.3 v4 2MiB 最坏页真实 BFF

用既有真实 100 群 × 8192 字节消息种子（只读探针，不改数据），独立重跑 [test fixture probe](../../verification/phase2-20261217/scripts/v4_worst_page_probe.mjs) exit 0，`failures=[]`（[rerun](logs/worst-page-probe-rerun.json)）：`limit=100` → **502，142 bytes，`sync_response_too_large`，无 token、无页段**；`limit=40` → **200，2,006,049 bytes，v4 token 且含 `sticker_favorites` 页**；1/5/10/20 全部 200 且 v4；`first_success_limit=40`。这验证了超限不截断、不推进 cursor、不假成功；旧 HTTP 客户端无版本 gate 的残余风险见 §5.4。

### 3.4 Web 静态/单测

`cmd /c pnpm.cmd test`（Windows Node）exit 0，**88/88** 通过（[log](logs/web-unit-tests.log)），含同步 token/分页/失败回退、Files/Main 安全白名单、sticker 布局安全、群聊布局规则等；与 owner 报告数字一致。

### 3.5 数据库/迁移/权限的真实核对

详细 SQL 与输出见 [scripts](scripts/) 与 [logs](logs/)：

- 迁移版本、FK=0、UUID=0、表/约束/索引/部分唯一索引计数与清单、runtime/migrator 权限均已从活库直接读取；迁移 checksum 10/10 对当前 SQL 绑定（§2）。
- 独立连接核对的不变量全部为 0：session/device/credential 孤儿；room_members/messages/room_pairs/room_events 孤儿；active owner 非恰一；disbanded 活跃成员；重复 active 成员；direct pair；friendship 顺序；favorite 墓碑形状；outbox 聚合约束/事件类型；group/direct 类型状态；join_seq/read_seq 边界。Files 引用孤儿 0、全部引用已确认、ready 文件引用形状正常。
- 6 个 `files.state='uploading'` 行（创建于 09:28:43Z 的 byte 测试客户端中断窗口）仍存在、大小 0、不可见且不被引用；Files 默认 upload/unbound GC 宽限 24h，未做清理（§5.2）。
- 未发现必需的不变量失败或失败 Outbox 状态（pending=0、failed=0）。

### 3.6 直接基础设施与独立故障抽查

- **NATS JetStream**（真实协议、项目凭据在内存中，不打印；[direct-infra](logs/direct-infra-checks.json)）：health PING 成功；`SYNCWAVE_COLLABORATION_EVENTS` messages=86,974 / consumers=1，`SYNCWAVE_FILES_REF_EVENTS` messages=33,670 / consumers=1；`SYNCWAVE_REALTIME_DLQ` messages=1，`SYNCWAVE_FILES_REF_DLQ` messages=6。DLQ 保留来自已记录的 poison/故障注入测试，未清理；并非 0。
- **MinIO**：`/minio/health/live`、`/minio/health/ready`=200；匿名访问根与 `syncwave-files` bucket 均 403（私有）。
- **Redis**：项目 health ACL 用户 `PING` → `PONG`（[redis-ping](logs/redis-ping.txt)）。
- **独立 PostgreSQL 停启抽查**：[fault-spotcheck-postgres](logs/fault-spotcheck-postgres.txt) — 项目自有 PostgreSQL 停 20s（17001/17002/17005 ERR；17003/17004 保持 200，符合其无业务库依赖），启动后 0.35s 内 17001–17005 全部 200，outbox pending=0；之后独立 live 探针再次 103/103 通过（[post-fault probe](logs/independent-live-probe-post-fault.json)）。这**不替代** two-round 全矩阵；后者见 §4/§5。
- **跨项目**：无操作其它项目容器/端口/卷；项目 12 容器与其它项目 11 容器在终态并存的快照见 [final-state](logs/final-state.txt)。

### 3.7 秘密扫描

- 证据/文档扫描（[secret_scan.mjs](scripts/secret_scan.mjs)，[结果](logs/secret-scan.json)）：1,764 个文本文件；从 11 个本地 env 文件在内存加载 30 个唯一凭据值并逐值检索，**不打印值**。未发现任何 access/refresh token、WS ticket、file grant 形成值，未发现 DB/Redis/NATS 密码、service token、sync/grant 密钥、MinIO/S3 secret key、带真实密码的 DSN；12 条 DSN 形状命中全部为文档中的占位示例（`likely_placeholder=true`）。
- 但发现 **18 处 S3 access-key 标识符**（`FILES_S3_ACCESS_KEY` / `FILES_TEST_S3_ACCESS_KEY` 的取值，同时被用作服务用户名和测试 bucket 名称）出现在 `im-files/files` 的部分证据日志/脚本/REPORT 与一个设计草案（`files-design.md`）中；**未发现对应的 secret key**。它属于凭据标识符层面的证据卫生问题，不是当前授权访问的充分条件，建议 Lead 决定是否脱敏（§5.2）。
- 项目容器日志扫描（[scan_live_logs.py](scripts/scan_live_logs.py)，[结果](logs/live-log-secret-scan.json)）：12 个容器各最多 20,000 行，未命中任何 env 凭据精确值、token/grant/DSN 形状值。
- 未发现报告隐藏失败/限制；相反，owner/verification 报告保留了大量失败尝试（见 §4）。

### 3.8 复用证据的原始数据审计

独立写审计脚本 [audit_evidence.mjs](scripts/audit_evidence.mjs) 读取最终窗口/Phase 2 原始 JSON 与 exit 文件（[结果](logs/evidence-audit.json)），核对报告数字：

- 类 A：4 场景 × 3 档 × 1000 = 12,000/12,000 有效，`failures=[]`，exit 0；P99@10 = send 16.455 / invite 21.633 / rooms.list 15.216 / pin 10.194ms。
- 类 B：9,000/9,000 有效、0 HTTP 失败，exit 1；失败清单精确为 send@5 53.874ms、send@10 76.261ms、invite@10 92.480ms（均 >50ms 核心目标；<100ms 硬门槛满足）；rooms.list@10 12.805ms。
- Files JSON：9,000/9,000 有效，exit 0，P99@10 metadata single 10.449 / batch10 14.237 / file-grants 10.878ms；Stickers JSON：9,000 样本，exit 0，P99@10 favorite add 20.538 / remove 14.329 / sync v4 14.529ms。Phase 2 Files/Stickers extra 6,000–9,000 样本均 `all_core_targets_met=true`，exit 0。
- SQL P99：Collaboration 37 查询、Files 26 查询 × 1000，`complete=true`、`failures=[]`；在线 SQL 最大 2.018ms（Collaboration）、Files 非 GC 最大 0.406ms；类 C `gc_ready_unbound` 20.916ms、`gc_ready_released` 8.795ms（≤50ms）；日志开销 A/B 已记录。SQL 所引用 schema/seed/queries 文件 SHA-256 与记录**逐项相等**。
- 字节预算：1KiB/1MiB/10MiB × 1/5/10 每组合 100/100 有效；25MiB 精确 20/20 接受、+1 20/20 413；5MiB sticker/room_avatar 精确/超限各 20/20；206/304/416 各 20/20；取消 `aborted=true` 且首块已读。100k 真实上传：100,000/100,000（exit 0，252.673s，395.8/s，status 全 201）。
- 2MiB 最坏页 Probe：证据 raw 数字与本轮重跑一致（§3.3）。
- Phase 2 两轮 fault 原始证据：22 个服务×轮 probe 全部 `failed=false`、probe_exit=0、stop/start=0、recovery_ok=true、outbox pending=0（本轮脚本审计）；详见 §4。
- 全部缺失项、失败尝试、GC worker/ID budget blocked 等在 Verification 报告中如实保留，未发现被隐藏的失败项。

## 4. 复用证据、为何可绑定最终环境与复用边界

| 复用证据 | 内容 | 绑定依据 | 本轮边界 |
|---|---|---|---|
| [final-freeze REPORT](../../final-freeze/20261217-01/REPORT.md) 与 [env-capture](logs/env-capture.txt) / [final-state](logs/final-state.txt) | 最终 Rust 冻结、重启、exe hash | 本轮独立读到相同 `/proc/1/exe` 与 target 哈希；冻结后无 Rust 源文件变更 | 本轮未重建、未重启 app 容器 |
| [g2/collaboration](../../g2/collaboration/REPORT.md)、[followup](../../g2/collaboration/followup-20261216/REPORT.md)、[g2 realtime](../../g2/realtime/20261216-apply/REPORT.md) | 0003/0004、联系人/群、17 接口覆盖与负向 8/8、outbox/Router/WS 证据 | 迁移 checksum 对当前 SQL 匹配；v4 后最终回归另有 owner 证据；本轮独立重跑核心 API/WS | 老 0003 证据中的 v3 数字不用于 v4 性能结论；不重跑全部 owner fixture |
| [g2 web](../../g2/web/20261217-apply/REPORT.md)、[pin web](../../pin/web/20261217-apply/REPORT.md)、[im-files web](../../im-files/web/20261217-apply/REPORT.md)、[im-stickers web](../../im-stickers/web/20261217-apply/REPORT.md)、[group-layout](../../group-chat-layout/20261217-apply/REPORT.md) | Web/Electron 功能与回归；最终布局包全量回归；500 成员 E2E | 最终包 hash 与本轮一致；布局源码 manifest 当前 0 失配；本轮独立跑了 6 组真实 Electron E2E；500 成员群在活库中独立查到 500 active，并查看截图/日志 | 未独立重跑 owners 全部 Electron 用例（尤其 23/23、500 成员 11 分钟 UI、全量无障碍专项）；这些作为复用证据 |
| [pin backend](../../pin/20261217-apply/REPORT.md)、[im-files files](../../im-files/files/REPORT.md)、[im-files collaboration](../../im-files/collaboration/20261217-apply/REPORT.md)、[im-files realtime cutover](../../im-files/realtime/20261217-cutover/REPORT.md)、[im-stickers collaboration](../../im-stickers/collaboration/20261217-apply/REPORT.md)、[im-stickers files](../../im-stickers/files/REPORT.md) | 迁移、真实 PG/MinIO/NATS/worker、31/31 favorite E2E、28/28/31/31 Files 回归等 | 迁移 SQL checksum 匹配；最终 Rust exe 与迁移版本 7/1 及 Files user aggregate 状态的活库一致；本轮独立验证了主要生命周期与回读 | 未逐一重跑 owner 的 31/31 等脚本；不将 owner 自测声称为本轮独立执行 |
| [no-foreign-keys](../../no-foreign-keys/20261216-apply/REPORT.md) + 活库 | 无 FK/UUID、迁移权限 | 本轮直接 SQL 复核三库 FK=0/UUID=0、runtime 授权与不变量 | 未独立重跑 fresh/upgrade/rollback 迁移契约测试；复用 owner 在最终 SQL 上的结果（迁移文件 mtime 早于其测试与 freeze，checksum 已绑定） |
| [final-window REPORT](../../verification/20261217-final-window/REPORT.md) / [phase2 REPORT](../../verification/phase2-20261217/PHASE2-REPORT.md) / [gap audit](../../verification/20261217-gap-audit/GAP-MATRIX.md) | 类 A/B/C 性能、SQL P99、字节预算、100k 上传、两轮 fault 矩阵、2MiB 最坏页、v4 cutover | 冻结后可执行文件哈希一致、无共享 target 写入、最终源码未变；本轮逐项审计 raw JSON/exit 文件并重跑 2MiB 探针；迁移 checksum 绑定；SQL 文件 hashes 绑定 | 未独立重做性能负载、SQL 1000 次采样、100k MinIO 对象计数、完整两轮 11 组 fault；这些为复用证据。两轮 fault 的 22 个 probe 与退出码已逐项审计，另做了独立 PG 停启/103 项探针抽查 |

**为什么可绑定**：最终 Rust 源码在冻结后未变，运行 exe = 冻结 target；活库迁移 checksum 与当前 SQL 完全一致；Web 最终包哈希与当前源码/asar 一致，且关键运行结果均为 v4/0007 后的最终组合。旧 UUID/pre-ID 证据、旧 revision 性能数字均未用于本结论。

## 5. 失败/未验证/waived/blocked、容量限制与残余风险

### 5.1 必需的失败/阻塞项

范围内**未发现**必需的 `failed` 或未获 Lead 豁免的 `blocked` 项。所有本轮独立重跑的失败尝试（首次 live probe 的单个 WS 检查）已保留并归因，重跑通过。

### 5.2 非阻塞观察/缺陷候选（需披露，不冒充通过）

1. **S3 access-key 标识符出现在既有证据/设计文档**：18 处精确命中（见 §3.7），涉及 `im-files/files` 的 `REPORT.md`、`logs/live-resources.txt`、若干 provisioning/fault 脚本与 `docs/refactor/.../files-design.md:275`；值是项目本地 MinIO 服务用户/测试 bucket 名称，**secret key 未出现**。无密码/token/grant/DSN/secret key 泄露。建议 Lead 决定是否脱敏；该点在 Lead 可在交付前处理，不改变程序功能判定。
2. **6 个 `files.state='uploading'` 行**：来自 2026-12-17T09:28:43Z 被记录的字节测试失败尝试（客户端连接中断/脚本中止），大小 0、非 ready、不可见、无引用；Files 默认 upload GC 宽限 24h 保留，未做无授权清理。属于测试遗留/待 GC，不是可见对象泄露。
3. **DLQ 保留**：NATS `SYNCWAVE_REALTIME_DLQ`=1、`SYNCWAVE_FILES_REF_DLQ`=6，全部来自 owner 已记录的 poison/故障注入测试；按设计保留，不能宣称 DLQ=0。
4. **测试数据残留**：100k Files/对象、byte 测试对象、500 成员/大量测试账号与群、约 4600+ Identity 用户等均在项目自有库/桶中；无清理授权，未清理。
5. **未复现的两处观察**：本轮首次探针的单次 Gateway B WS 握手失败（随后 4/4 + 重跑 103/103 均通过）；owner 500 成员 fixture 第 1 次 6 并发注册遇到一次 Identity `register` 500（第 2/3 次并发 3 未复现，测试最终通过）。均保留为残余风险，不宣称根因已解决。
6. **B 类容量限制**（Lead 已裁决为容量限制，非门禁）：见 §5.3，不宣称满足 ≤50ms 核心目标。
7. **完整 limit 递减链**：真实数据只能触达 50→25；50→25→…→1 与 limit=1 失败路径由单测/Main policy 测试覆盖，未用真实 2MiB 数据全链触发。
8. **Web 全量回归/无障碍细项**：本轮独立执行了 6 组真实 Electron E2E；其余 owner 回归（23/23、G2/Stickers/Files 布局、屏幕对比度/44px/IME/reduced-motion 全项）是复用证据，未逐项独立重跑。

### 5.3 B 类与类 C 的准确口径（不得混用）

- **类 A**（独立房间/群/用户场景，1/5/10 各 1000）：send P99@10 16.455ms、invite 21.633ms、rooms.list 15.216ms、pin 10.194ms，均 ≤50ms 核心目标（且 <100ms 硬门槛）；class A 复验 `all_core_targets_met=true`。
- **类 B**（同一热房间，Lead 定义为容量压力，不适用 A 的通过宣称）：send@5 53.874、send@10 76.261、invite@10 92.480ms，超出 50ms 核心目标；硬门槛 <100ms 仍满足；9,000/9,000 有效、0 HTTP 失败；锁等待样本表明为 room 行锁/Router `FOR SHARE` 串行与 outbox/连接池（PG_POOL_MAX=5）限制；exit 1 记录保留。**未按 ≤50ms 判定通过。**
- **类 C**（后台维护查询，独立预算 ≤50ms）：Files GC `gc_ready_unbound` P99 20.916ms、`gc_ready_released` 8.795ms；在线 SQL/JSON 门槛不因此放宽。GC worker 真实 100k 吞吐/资源影响仍未验证（§5.4）。

### 5.4 Lead 已声明的未验证/waived/blocked 限制（不宣称通过）

1. **旧 UUID DB-rejection：waived/unverified** — 旧库经用户授权销毁，无法重演拒绝日志；pre-reset schema 快照存在但不视为已验证。未宣称。
2. **旧 S7/P1 最终验收：不在本程序执行/不宣称** — 当前程序最终验收以 BIGINT 基线、本计划与各 change 最终证据为准；旧 UUID S1–S6/S7 仅历史。
3. **100k Files GC worker 吞吐/资源（短宽限/隔离实例）**：未验证/blocked；100k 真实上传已实测（100,000/100,000），但默认 GC 宽限使其不具备 GC 资格，隔离实例未构建，不宣称 GC worker 吞吐/对在线影响通过。
4. **Snowflake 生成器 1/5/10×100k 微基准与 ID negative baseline**：未验证/blocked；未构建/执行，不宣称通过。
5. **最终 revision 上完整 S4 WS/DLQ/poison/在途故障 fixture 全量重跑**：未完成；仅有本轮独立覆盖的 WS v3/旧协议 gate、两轮容器故障/恢复证据审计、PG 停启抽查与保留的 DLQ 证据；不宣称完整 S4 故障矩阵通过。
6. **其它未单独验证的规模/接口**：Pin GET/详情等独立 1/5/10×1000 JSON 采样、Files 部分内部/worker verify、Stickers favorite files-worker verify 延迟、100k+ 收藏/大量墓碑的真实 HTTP 页性能、完整 1/5/10×1000 的每接口矩阵（A 类关键场景已有；B 类限制见 §5.3）、500 成员真实 UI 的独立重跑、完整迁移 fresh/升级/回滚的独立重跑、两轮完整 fault 的独立重跑（已审计 + PG 抽查）、真实 MinIO 对象总数（由 owner 日志/DB 行数复用）。
7. **产品/安全配置残余债务**（不属本轮范围，不得宣称已实现）：原始图片 EXIF/GPS 保留（缩略图去元数据）；病毒扫描、配额、限流、用户删除、管理员硬删不在本轮；收藏无数量上限/限流、墓碑不自动清理；旧 HTTP 客户端无版本 gate；`SYNCWAVE_FILES_READ_GRANT_SECRET`/服务 token 轮换无双密钥/协调切换；截图/参考布局范围外能力未实现（符合范围）。

**旧 `bigint-snowflake-ids` 独立复核（[INDEPENDENT-ACCEPTANCE](../../../bigint-snowflake-ids/20261216-apply/INDEPENDENT-ACCEPTANCE.md)，当时 `blocked`）旧阻塞项的去向**：Electron 主机启动失败已通过“打包后复制到普通 ACL 临时路径”获得真实 E2E（本轮独立复验）；旧 UUID 库拒绝已 waived/unverified；旧 S7 不在本程序执行/不宣称；旧隔离认证/预算等由本程序最终验证窗口的 A/B/C/SQL 与两轮故障证据接续，但 **ID 生成器 1/5/10×100k 微基准与 ID 专项负向基线仍未验证**，完整 S4 故障 fixture 也未全量重跑；证据绑定已由本报告清单/exe/包/迁移 checksum 完成。旧 ID 复核中的 Electron/旧 UUID/故障/预算/S7 各项未被静默忽略，按本报告 §5.4 逐项归类。

**为何以上不阻断**：Lead 已明确将当前程序最终验收限定为“当前功能/真实依赖链路/SQL EXPLAIN+P99/核心接口 A 类 P99/两轮故障恢复/Electron/最终独立验收”，并将 100k GC worker、Snowflake 微基准、完整 S4 矩阵等列为**未验证限制**而非本轮门槛；B 类单热房间明确记录为容量限制；旧 UUID 与旧 S7 已 waived/不宣称。本轮已独立验证范围内关键功能/真实链路/DB/Electron/故障抽查，并对复用证据完成 raw-data 审计和环境绑定；因此这些限制不构成当前范围签字的阻塞。若用户要求生产容量、旧 ID baseline 或完整 S4 故障矩阵，须另开窗口补测，且不得引用本报告的 `passed` 作为那些项目的通过依据。

## 6. 对用户 goal / 冻结验收要求的逐项结论

| 冻结要求/用户目标 | 结论 | 证据与边界 |
|---|---|---|
| G2 联系人/好友申请状态机/双向关系/私有备注/拉黑/解禁/好友门禁 | **passed** | 本轮 103 项探针独立覆盖门禁/备注/隐私/block/解封/解好友/历史；owner 覆盖 17 接口与 8/8 负向；DB 不变量通过 |
| G2 群创建/邀请/500 上限/资料版本/角色/禁言/转让/退出/移除/解散/事件最小化 | **passed** | 本轮探针覆盖核心群流程；owner group 集成/500 成员 fixture；活库 owner/解散不变量与 outbox 类型白名单通过；500 成员 UI 复用 owner 第 3 次通过 + 活库 500 active 核实 |
| Pin API/同步/重入/版本/排序/无副作用 | **passed** | 本轮探针 pin 设置/幂等/非成员/sync；Electron pin 3/3 独立；最终窗口 P99@10 10.194ms；Pin 其它 GET 未单独 1000 采样（§5.4） |
| Files 上传/读取/grant 30s/群头像/GC/引用/撤回/消息预生成 | **passed** | 本轮探针上传/消息/grant/撤回/群头像/字节一致；owner 31/31 生命周期与 34 Files 测试；类 C GC 查询 ≤50ms；100k GC worker 吞吐未验证（§5.4） |
| Stickers 收藏/来源资格/墓碑/版本/grant/发送/普通 image 排除/sync v4 收藏页 | **passed** | 本轮探针收藏/取消/资格/页面/权限；Electron stickers 1/1；owner 31/31 favorite E2E；规模/上限债务见 §5.4 |
| sync v3/v4、WS v2→v3 gate、token reset、2MiB 最坏页、Router 不消费 Files 流 | **passed** | 本轮探针 v4/旧 token/WS gate/两网关；2MiB 最坏页独立重跑；WS/Router/Outbox→NATS→Files worker 的完整 S4 故障 fixture 未全量重跑（§5.4），已有 Router 证据复用 |
| Electron 真实打包/UI/无障碍/安全边界/群聊参考布局 | **passed** | 本轮 6 组真实 Electron E2E 独立通过（布局/管理/Stickers/Pin/Chat/Files）；最终布局包 hash/asar/源码 manifest 绑定；其余 owner 全量回归/无障碍矩阵复用（未逐项重跑，§5.2） |
| 性能 A 类核心接口、类 C 后台查询、SQL EXPLAIN/P99 | **passed** | 原始 JSON/exit 审计（§3.8）；类 A 全部 ≤50ms；类 C ≤50ms；SQL 63 查询 ×1000 complete；未独立重做负载/SQL 采样（复用边界） |
| 性能 B 类单热房间 | **容量限制，不宣称通过** | 最终窗口 exit 1，send@5 53.874、send@10 76.261、invite@10 92.480ms；9000/9000 有效、0 HTTP 失败；<100ms 硬门槛满足；按 Lead 裁决记录容量约束 |
| 两轮真实故障/重启/恢复矩阵 | **passed（审计复用 + 独立抽查）** | Phase 2 两轮 11 组：22/22 probe exit 0、stop/start 0、recovery true、outbox pending 0（本轮逐项审计）；本轮独立 PG 停启 20s、0.35s 恢复、故障后 live probe 103/103；未独立完整重做 22 次（§5.4） |
| BIGINT 雪花 ID / 无外键基线 / 迁移与权限 | **passed（当前范围）** | 活库 FK=0/UUID=0、迁移 checksum 10/10 匹配、runtime DML 权限/无 DDL、约束与不变量；旧 UUID 拒绝 waived，ID 生成器微基准/负向未验证（§5.4） |
| 安全/权限/负向基线/日志与证据不泄密 | **passed（有一项卫生观察）** | 本轮探针覆盖无好友/越权/旧 token/旧 WS 协议/grant 绑定错误/跨用户/撤回/取消收藏等负向；容器日志扫描 0 命中、证据未发现密码/token/grant/DSN/secret key；S3 access-key 标识符 18 处待 Lead 决定脱敏（§5.2） |
| OpenSpec 工件一致与 `validate --strict` | **passed（validate）；任务勾选待 Lead** | 7 个 change strict 全部通过；g2/pin/bigint/no-FK 任务已全勾选；im-files 1/8、im-stickers 0/8、im-group-chat-layout 0/1 仍空（本轮不得改，交 Lead 在证据成立后处理） |
| 最终独立验收报告与清单 | **passed（本报告）** | 独立 Agent 出具；未以通过项抵消未验证/waived/容量限制项；所有限制单列 |

**总体结论**：当前程序范围 **`passed`**；上述“未验证/waived/blocked/容量限制”不宣称通过，也不被其它通过项抵消。

## 7. 需要 Lead 的后续动作（本 Agent 未修改任何其它文件）

1. **OpenSpec/文档状态收尾**：更新 AGENTS、README、执行计划、最终验收计划及证据索引状态；在真实证据成立后勾选 `im-files`（7 项未勾）、`im-stickers`（8 项未勾）、`im-group-chat-layout`（1 项未勾）等任务的必要项。`g2-contacts-groups`、`im-conversation-pin`、`bigint-snowflake-ids`、`im-no-foreign-keys` 当前已全勾选。不要在最终对外状态中把未验证限制写成通过。
2. **证据卫生决定**：决定是否对 `im-files/files` 证据与 `files-design.md` 中的 S3 access-key 标识符做脱敏；若做，只改对应文档/证据并重新扫描，需保持既有测试事实不变。另可考虑清理 6 个 `uploading` 行（按 Files GC 规则等待到期或经授权处理）。
3. **测试数据与 DLQ 清理决定**：100k seed 行/对象、byte 测试对象、500 成员 fixture/大量测试账号、DLQ 条目等清理需单独授权；本轮未清理。清理后任何受影响的性能/规模数字需重新复核。
4. **若需要范围外结论**：100k Files GC worker 短宽限/隔离实例吞吐、Snowflake 1/5/10×100k 微基准与 ID negative baseline、完整 S4 WS/DLQ/poison/在途故障矩阵、生产容量/发布演练，须另开窗口/单独授权；本报告不为其签字。
5. **Git/交付**：本结论不自动授权提交/推送/归档/生产部署。由于最终代码仍在未提交工作树中，Lead 若决定提交，先按授权流程执行；提交后 revision 可用 Git 表示，但本报告的清单/哈希仍是本次验收的事实绑定。
6. **残余观察**：可另行调查/记录本轮单次 Gateway B WS 握手未复现的失败与 owner 的 Identity register 500 单次观察；两者不阻断本次范围，但应在最终公开说明中保留。

## 8. 证据与清单索引

- 本报告：[REPORT.md](REPORT.md)；命令/退出码/关键输出：[commands-executed.txt](commands-executed.txt)
- 最终工作树清单：[source-manifest.sha256](source-manifest.sha256)（SHA-256 `0244ddf9447141d0d28305c22b41f9dd82c65daf008e99352e35bc26e6482fd4`）、[source-manifest-meta.json](source-manifest-meta.json)；本目录完整性清单：[acceptance-files.sha256](acceptance-files.sha256)
- 环境/终态：[env-capture.txt](logs/env-capture.txt)、[final-state.txt](logs/final-state.txt)、[migration-checksum-binding.txt](logs/migration-checksum-binding.txt)
- 独立运行：[independent-live-probe-rerun.json](logs/independent-live-probe-rerun.json)、[independent-live-probe-post-fault.json](logs/independent-live-probe-post-fault.json)、[worst-page-probe-rerun.json](logs/worst-page-probe-rerun.json)、[electron E2E logs](logs/)、[web-unit-tests.log](logs/web-unit-tests.log)、[db-checks](logs/db-collaboration.txt)、[fault-spotcheck-postgres](logs/fault-spotcheck-postgres.txt)、[direct-infra-checks](logs/direct-infra-checks.json)、[redis-ping](logs/redis-ping.txt)
- 审计：[evidence-audit.json](logs/evidence-audit.json)、[secret-scan.json](logs/secret-scan.json)、[live-log-secret-scan.json](logs/live-log-secret-scan.json)
- 脚本：[scripts](scripts/)（manifest、DB SQL、live probe、WS 复查、v4 最坏页复用探针调用、fault 抽查、证据审计、秘密扫描、source manifest 等）
- 复用证据入口：[final-window](../../verification/20261217-final-window/REPORT.md)、[phase2](../../verification/phase2-20261217/PHASE2-REPORT.md)、[gap audit](../../verification/20261217-gap-audit/GAP-MATRIX.md)、[final freeze](../../final-freeze/20261217-01/REPORT.md)、[G2](../../g2/collaboration/REPORT.md)、[pin](../../pin/20261217-apply/REPORT.md)、[Files](../../im-files/files/REPORT.md)、[Stickers](../../im-stickers/collaboration/20261217-apply/REPORT.md)、[群聊布局](../../group-chat-layout/20261217-apply/REPORT.md)、[no-FK](../../no-foreign-keys/20261216-apply/REPORT.md)

**声明**：本报告未打印任何密码/token/grant/DSN；扫描输出仅含规则/路径/计数。本报告不等于提交/合并/推送/归档/生产授权；未将任何 goal 标记为完成。
