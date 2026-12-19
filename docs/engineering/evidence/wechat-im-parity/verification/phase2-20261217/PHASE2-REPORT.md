# Verification Phase 2 — 真实执行结果（非最终独立验收）

日期：2026-12-17（UTC）；owner：`verify-performance`；窗口：约 09:12–09:51Z（Web layout ALL-CLEAR 后，Web 报告写作为非 live）。**本文件不签最终 passed/failed/blocked；记录真实结果、失败尝试与精确 blocker。**

安全/绑定：仅操作项目自有容器/资源；未触碰其它项目；未改产品代码/阈值；未 build/写共享 target。`/proc/1/exe` hashes 在 Phase 2 开始/结束完全一致（`../phase2-20261217/live-baseline-phase2-start.txt`、`live-baseline-phase2-end.txt`）：identity `e00d96db…`、collaboration `e9c333e4…`、outbox `19be2417…`、gateway A/B `2b551468…`、router `eef73d58…`、files `55d4b8b4…`、files-worker `a350fc94…`；迁移 Collaboration 1–7/Files 1/Identity 1–2；结束健康 17001–17005=200；Outbox 全部 published（206,280），pending=0；无残留临时库/采样器。

## 1. 额外 HTTP JSON P99（类 A 独立用户/房间/文件）

### 1.1 Files extra（`files_extra_perf.mjs`，wrapper label `phase2-files-extra-clean`）

- 首次 label `phase2-files-extra`（09:13:36–09:14:56Z，exit 0）期间 wrapper 检测到 3 个 electron.exe（lead/impl-web 确认为其 chat-pin root-cause 本地非 live Electron/Playwright probe），已标记 **NOISY**（`logs/phase2-files-extra.NOISY.txt`），不计入干净证据；干净重跑 **exit 0**，9000/9000 有效、0 失败，Web 测试进程检测 false。
- 场景（1/5/10 档 P99，ms；1000 有效样本/档）：`A.files.message_send.image` 31.562 / 18.634 / **37.809**（@10 P50 16.189、P95 25.637）；`A.files.message_recall` 13.276 / 14.981 / **18.738**；`A.collaboration.room_avatar.patch` 46.036 / 18.635 / **32.043**。全部 ≤50ms；真实 Files reserve/release、Outbox、版本守卫；无失败。

### 1.2 Stickers extra（`stickers_extra_perf.mjs`，label `phase2-stickers-extra`）

- **exit 0**；6000/6000 有效、0 失败；wrapper 期间仅检测到 DSH 自身 node wrapper（无 electron；`busy-during` 只有 node.exe），结果无 Electron 干扰。
- `A.stickers.message_send.favorite` P99 @1/5/10 = 19.542 / 21.061 / **25.637**ms；`A.collaboration.file_grants.sticker_favorite10` = 5.344 / 7.273 / **10.115**ms；全部 ≤50ms；setup 100 个真实上传 sticker + active favorite；send 为 favorite basis（真实 Files reserve）。

### 1.3 Pin 扩展 / 类 A 重跑（`class_a_perf.mjs`，label `phase2-a-clean`）

- **exit 0**；6 场景 × 3 档 × 1000 = 18000/18000 有效、0 失败；无 Web 测试进程。
- P99@10：send 15.031ms、invite 18.525ms、rooms.list 16.326ms、pin PUT 10.223ms、**rooms.detail 11.455ms**（含 membership.pinned/preferences_version）、**sync v4 rooms pin page 31.361ms**（真实 BFF，token v4.、rooms membership pin 字段）；全部 ≤50ms。

### 1.4 v4 2MiB worst page（既有 seed + `v4_worst_page_probe.mjs`）

- 真实 seed `g2_sync_worst_page_seed.mjs` exit 0（100 个真实群、8192-byte U+0001 消息，owner `g2worst107b3f8943a0d2f9`）；probe **exit 0**。
- BFF `/v1/sync`：`limit=100` → **502, 142 bytes, code `sync_response_too_large`, has_token=false**；`limit=40` → 200, **2,006,049 bytes**, token `v4.`, `sticker_favorites` 页存在、rooms.items=40；`limit=1/5/10/20` 全部 200 且 v4 token/favorites 页；first_success_limit=40；failures=[]。结果 `logs/worst-page-probe.json`、`logs/worst-page-seed.json`。

## 2. Files Byte Transfer Budget（`files_bytes_perf.mjs`）

### 2.1 失败尝试（全部保留，不隐藏）

1. `phase2-bytes`（09:22:58Z，**exit 1**）：脚本缺陷——download 使用非上传者 owner token 导致 5/10 档下载 401/404（1KiB/1MiB/10MiB 的 5/10 档 valid 低，1 档 100/100）；且 25MiB+1 边界 fetch 遇 ECONNRESET 崩溃。日志保存为 `logs/node-perf-phase2-bytes-attempt1-script-bug.*`。修复：下载使用上传 owner；边界异常捕获。
2. `phase2-bytes-clean`（09:25:06Z，**exit 1**）：下载 100/100 全部成功（1KiB/1MiB/10MiB × 1/5/10）；25MiB+1 / 5MiB+1 拒绝仅 3–4/20 返回 413，其余为 Node fetch 客户端 ECONNRESET（服务端收到超限声明后提前关闭连接）；**exact 25MiB 接受 20/20**、**5MiB sticker/avatar exact 接受各 20/20**（合法真实 PNG fixture 被 Files 接受）。保存为 `node-perf-phase2-bytes-attempt2-boundary-client-reset.*`。修复：超限拒绝改用 header-only 声明 Content-Length 等待真实早期 413（`probe_oversize_rejection.mjs` 验证 25MiB/message、5MiB/sticker、5MiB/room_avatar 均 413 `payload_too_large`）。
3. `phase2-bytes-clean2`（09:27:30Z，**exit 1**）：1KiB/1MiB 全档 100/100，10MiB 1/5 档 100/100，10MiB@10 upload 阶段出现 `connect ETIMEDOUT 127.0.0.1:17005`；Files 服务随后 `/health/ready` 200、容器运行正常，后续干净重跑通过。保存为 `node-perf-phase2-bytes-attempt3-files-connect-timeout.*`。记录为真实观察到的瞬时连接超时（高字节量连续测试与累积负载/主机负载下），未证据归因为确定产品缺陷；不隐藏。修复：脚本对上传网络错误记录失败而非崩溃。
4. **`phase2-bytes-clean3`（09:29:22–09:31:04Z，exit 0）**：干净结果如下。

### 2.2 干净结果（attempt4，exit 0；100/100 valid for every size/tier; 无失败）

| Size | Tier | Upload P99 ms | Download P99 ms | Download first-byte P99 ms | Download P50 ms | Valid upload/download |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| 1KiB | 1 / 5 / 10 | 19.490 / 18.461 / 23.916 | 5.771 / 6.963 / 11.181 | 5.729 / 6.945 / 11.161 | 4.068 / 4.662 / 6.252 | 100/100 各 |
| 1MiB | 1 / 5 / 10 | 412.631 / 408.937 / 459.847 | 16.007 / 96.482 / 61.291 | 10.304 / 87.513 / 58.819 | 9.574 / 36.347 / 42.759 | 100/100 各 |
| 10MiB | 1 / 5 / 10 | 518.300 / 1366.849 / 1498.586 | 41.651 / 254.002 / 449.774 | 9.691 / 128.856 / 252.784 | 29.570 / 123.949 / 270.358 | 100/100 各 |

- 10MiB@10 有效吞吐：upload 约 142.7 MB/s、download 约 350.2 MB/s（本次环回/项目 MinIO，非生产容量承诺）；1MiB upload P95/P99 出现约 400ms 级跳升（多请求并发下 MinIO/Files 写延迟），结果原样保留。
- **边界**：25MiB exact 接受 20/20（201）；25MiB+1 拒绝 20/20（413 `payload_too_large`）；5MiB sticker/room_avatar exact 接受各 20/20、+1 拒绝各 20/20（均为真实 512×512 RGB 噪声 + legal tEXt padding PNG fixture，fixtures/manifest.json SHA 记录）；超限拒绝为 header-only 声明 Content-Length 的早期 413 验证（服务端真实门禁，未发送超限正文）。
- **Range/条件请求**：1MiB 文件 Range 206+1024 bytes 20/20、If-None-Match 304 20/20、Range 416 20/20；abort 取消 `aborted=true, first_chunk_read=true`。结果 `logs/node-perf-phase2-bytes-clean3.json`。
- 副作用/清理说明：本轮及失败尝试在项目自有桶写入大量对象（byte 多次尝试 + 100k seed）；未删除任何对象/数据，超出 lead 授权范围未做清理，需后续清理批准/GC 宽限。桶用量前/后与 MinIO 文件数见下。

## 3. 100k Real MinIO Objects + GC/worker 状态

- **Seeding 成功**：`seed_files_objects.mjs`（真实 Files API，1KiB×100000，并发10，purpose message）**exit 0**；`valid_uploads=100000, failed_uploads=0, statuses={"201":100000}`；elapsed **252.673s**（395.8 uploads/s）；upload ms p50 20.657 / p95 32.306 / p99 149.77 / max 1213.913。证据：`logs/node-perf-phase2-seed-100k.json`、`logs/seed-100k-before.txt`、`logs/seed-100k-after.txt`、`logs/seed-100k-verify.txt`。
- **真实行/对象计数**：`files` 总行 4,027 → 104,024；按本次 run 前缀 `p2-seed-0aa07f1b-%` 精确 **100,000** 行；`file_references` 3,344 → 3,339（期间 worker reconcile/GC 等产生变化，非 seed 引用）；MinIO 卷文件数（data+meta 等文件）11,151 → **167,077**；`du -sm` 19,941MB → 15,052MB（并发 GC/reconcile 与字节测试对象混合，不能把 du 当作 seed 精确增量）。`files_ready_unbound` 结束后 103,646。
- **GC/worker 吞吐：blocked（未完成 100k 规模 GC 吞吐预算）**。精确原因：
  1. 默认 Files worker GC grace 为 upload/unbound 24h、released 7d，batch 100、5min 周期（`services/files/src/config.rs`）；本轮新建 100k ready/unbound 文件在窗口内**不具备 GC 资格**，不能产生 100k 规模删除吞吐；
  2. live worker 不得调优/重启短 grace 以强制 GC：会删除非 seed 的 live 旧文件，违反 lead 安全边界/无删数授权；
  3. 隔离验证实例需要独立的 `syncwave_files` 数据库与 `syncwave_files_runtime` 角色（worker 启动硬校验 `current_database()='syncwave_files'` 且 role）及独立 MinIO bucket + 临时 Files server 重新灌 100k 对象；当前窗口未 provisioning 该隔离实例，因此无法安全测 worker GC 吞吐/资源影响。未伪造、未删 live 数据。
  - 可观察的 live worker 证据：09:30:53/09:35:54 reconcile cycle confirmed0/released4、5；09:36:00 `files_gc_cycle examined=3, marked=3, deleted=3, orphan_deleted=0`（正常小批量，不涉及新建 seed 文件）；worker 健康；SQL 级 GC 候选/未确认扫描 P99 已在 class C（≤50ms）证据中。100k GC 吞吐/连接/锁/对聊天影响仍需隔离实例或单独批准窗口。
- 100k seed 对象及 byte 对象仍在项目桶中；清理/过期需 lead 批准。

## 4. 两轮 Fault/Restart 矩阵（真实 stop/start + recovery probe）

执行：`run_fault_matrix.ps1 -Rounds 1,2 -ObservationSeconds 20`，覆盖 11 个服务组：identity、collaboration、outbox、router、realtime(A+B)、files、files_worker、redis、nats、postgres、minio；全部只操作项目自有 `syncwave-s1-*` 容器。每服务/轮：停 20s 观察窗口→启动→等待 5 个健康端点 200→等待 Outbox pending=0→运行真实恢复 probe（Identity 注册/登录两用户、好友申请/接受、建 direct 房间、文本消息、Files 上传 PNG、图片消息、BFF A/B `/v1/sync` v4）；保存前后 DB/Outbox/文件计数、容器状态、健康、日志/退出码。**两轮 22 次全部成功**：

- 所有 stop/start exit 0；恢复后 17001–17005 全部 200；recovery 时间（轮1/轮2 约）identity 2.18/2.16s、collaboration 2.16/2.17s、outbox 0.09/0.09s、router 0.06/0.08s、realtime 0.09/0.15s、files 2.17/2.17s、files_worker 0.07/0.08s、redis 0.06/0.09s、nats 0.89/0.72s、postgres 0.33/0.24s、minio 0.51/0.57s；所有轮 Outbox pending 0（drain 0.08–0.11s）。
- per-service probe exit 0 全部（22/22）；probe checks 全部 true（Identity/好友/房间/文本消息/Files 上传/图片消息/BFF A/B sync）。
- 故障窗口健康：identity 停→17001 ERR；collaboration 停→17002 ERR；realtime 停→17003/17004 ERR；files 停→17005 ERR；redis 停→17003/17004 ERR；nats 停→17003/17004 ERR；postgres 停→17001/17002/17005 ERR；minio 停→17005 ERR；outbox/router/files_worker 无健康端口停机时 5 个端点仍 200（容器状态分别记录）。
- 数据完整性：每次 pre→post 差值恰为 probe 新增（+1 rooms/+2 room_members/+2 messages/+4 outbox_events 行/+1 files/+1 file_references；Outbox pending 始终 0）；未发现重启造成的旧行丢失；恢复后真实读写成功。计数原始值在 `fault/round-{1,2}/<service>/{pre,post}.txt`、`probe.json`、`summary.txt`。
- **限制/未覆盖**：本矩阵为容器 stop/start + 恢复后 HTTP 探针；未执行 in-flight 请求/未知 ACK/WS 路由重放/毒事件/DLQ/S4 脚本/owner 旧 realtime_redis_outage/dependencies 等完整 fixture 集（这些仍需独立窗口/owner 兼容确认）；Router 重启未验证真实 WebSocket 投递（无 WS 客户端探针），仅容器状态/健康/BFF 路径；故障窗口期间仅记录 health 与容器状态，未做并发/消息丢失注入；不宣称全部故障/恢复验收通过。

## 5. 范围裁决 / ID / 未决项

- **旧 UUID DB-rejection**：按 lead/用户授权销毁旧库，**waived/unverified**；不重演。
- **S7/P1 旧最终验收**：Phase 2 **不执行/不宣称**（lead 范围裁决）。
- **ID generator 1/5/10×100k 与 ID negative baseline**：**blocked**；无现成脚本，Rust generator 基准需隔离 CARGO_TARGET_DIR 构建；本轮未构建/未执行，不伪造（见 `ID-BUDGET-NOTE.md`）。
- **100k Files GC/worker 吞吐**：**blocked**（见 §3 精确原因）；100k 真实上传/行数/对象存储增长已实测。
- **既有 v4 完整 fixture 套件**（web/owner 真实故障/毒 DLQ/S4 等）：未在本轮全部重跑；fault matrix 的覆盖边界见 §4。
- **最终独立验收**：未执行，由未参与实现的新独立 Agent 签署唯一结论；本 owner 不签 passed/failed/blocked。

## 6. 证据索引

- 额外 JSON 结果：`logs/node-perf-phase2-files-extra-clean.json|meta|stderr|exit`、`logs/node-perf-phase2-stickers-extra.*`、`../20261217-class-a-perf/logs/class-a-phase2-a-clean.*`、`logs/worst-page-{seed,probe}.json`。
- Byte：`logs/node-perf-phase2-bytes-clean3.json|meta|stderr|exit`、失败尝试 `logs/node-perf-phase2-bytes-attempt{1,2,3}-*`、`logs/oversize-probe.json`、`fixtures/`、`logs/node-perf-phase2-bytes-clean3.json` 内完整 sizes/tiers/boundaries/range/cancel。
- 100k：`logs/node-perf-phase2-seed-100k.json|meta|stderr|exit`、`logs/seed-100k-{before,after,verify}.txt`。
- Fault：`fault/round-{1,2}/<service>/{pre,during-health,during-containers,post,stop.log,start.log,probe.json,summary}.txt`（注意 `pre.txt`/`post.txt` 行含时间/health/collab_counts/outbox/files_counts/containers）；基线 `live-baseline-phase2-{start,end}.txt`。
- 脚本：本目录 `scripts/*.mjs`、`scripts/run_node_perf.ps1`、`scripts/run_fault_matrix.ps1`、`scripts/fault_recovery_probe.mjs`、`scripts/probe_oversize_rejection.mjs`、`scripts/make_png_boundary_fixtures.mjs`、`scripts/seed_files_objects.mjs`；`../20261217-class-a-perf/scripts/class_a_perf.mjs`。

## 7. Stand-down 最终状态（lead 2026-12-17 指示后，只读快照）

- lead 决定：**停止 live 测试；不清理 100k/byte 对象；不做进一步破坏性操作，直到 lead 决定。** 本节仅记录只读最终状态；之后未再执行 live 测试或清理。
- 最终只读基线：`live-baseline-final-state.txt`（由 `capture_baseline.sh` 只读采集；包含时间、容器/镜像、迁移/健康/行数、`/proc/1/exe` 与路径 SHA）；Phase 2 开始/故障矩阵结束的 `/proc/1/exe` hashes 一致：identity `e00d96db…`、collaboration `e9c333e4…`、outbox `19be2417…`、gateway A/B `2b551468…`、router `eef73d58…`、files `55d4b8b4…`、files-worker `a350fc94…`；窗口内未 build/未写共享 target。
- 结束健康：17001–17005 `/health/ready`=**200**；全部 `syncwave-s1-*` 容器 `running`（无停止/异常容器）；Outbox `published=206,289`、`pending=0`、`failed=0`；临时 PostgreSQL 验证库 `syncwave_verify_p99*` 数量=0；无采样器/Node 测试进程残留；Electron 进程=0。
- 最终测试数据计数（只读）：Collaboration `rooms=8,984`、`room_members=67,543`、`messages=80,084`、`outbox_events=206,289`、`user_sticker_favorites=132`；Files `files=104,047`（其中本轮 `p2-seed-0aa07f1b-%` 精确 `100,000` 行）、`file_references=3,362`；Identity `users=3,183`、`sessions=3,389`。MinIO：100k seed 对象与 byte 测试对象均保留（未删除/未清理）；MinIO 卷内文件计数在 post-seed 为 167,077、后续只读观察 107,488（MinIO 内部/GC 状态变化；Files DB 中 100k seed 行仍在）。清理/过期需 lead 单独批准。
- 明确留待最终独立 Agent 的 blocked/waived/unverified 候选：**100k Files GC/worker 吞吐/资源影响 blocked**（见 §3 原因）；**ID generator 1/5/10×100k 与 ID negative baseline blocked**；**旧 UUID DB-rejection waived/unverified；S7/P1 旧最终验收未执行/未宣称**；**WS 路由/在途请求/毒事件/DLQ/S4/owner 完整故障 fixture 未在 Phase 2 故障矩阵中全部重跑**；任何 5MiB/byte/100k 测试数据清理/桶状态变更未执行；**最终独立验收未执行**。本 owner 不签最终 passed/failed/blocked；仅回答事实问题/后续按 lead 指示。
