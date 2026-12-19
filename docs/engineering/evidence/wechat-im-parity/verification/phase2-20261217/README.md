# Verification Phase 2（剩余材料缺口）— 准备与状态

日期：2026-12-17（UTC）；owner：`verify-performance`；状态：**Phase 2 已获 START 并执行（09:12–09:51Z）；真实结果/失败尝试/阻塞见 [`PHASE2-REPORT.md`](PHASE2-REPORT.md)。本文件保留原准备/命令说明；不签最终结论。** 依据 lead 2026-12-17 Phase-2 指示；不修改产品代码/阈值，不写共享 target，不触其它项目。

## 1. 已准备（verification-only 脚本）

| ID | 缺口 | 脚本 | 覆盖/预期 | 状态 |
| --- | --- | --- | --- | --- |
| P2-B | Byte transfer budget | `scripts/files_bytes_perf.mjs`、`scripts/make_png_boundary_fixtures.mjs`、`fixtures/image-5MiB{,-plus1}.png` | 1KiB/1MiB/10MiB × 1/5/10 真实 Files 上传+下载（每 size/tier 每操作 100 样本，SHA-256/长度校验、首字节/总时长/吞吐）；25MiB 接受 20 + 25MiB+1 拒绝 20；**合法真实 512x512 RGB 噪声 PNG（带合法 tEXt padding，大小精确 5MiB / 5MiB+1，SHA 记录在 fixtures/manifest.json）** 用于 sticker/room_avatar 边界：两类 purpose 各 20 接受（201）+20 拒绝（413）；1MiB 文件 Range 206/If-None-Match 304/Range 416 各 20 次与 abort 取消；真实 MinIO；不打印 token/内容 | 脚本/fixture 已准备（fixture 已离线生成并校验字节大小）；**未 live 执行**（等 START） |
| P2-FJ | Files 文件消息发送/撤回/群头像 JSON P99 | `scripts/files_extra_perf.mjs` | 每 worker 独立 direct/group：image 文件消息 send（真实 Files reserve）、recall（使用同 tier send 成功消息，真实 release）、group avatar PATCH（两个真实 room_avatar 文件交替、expected_profile_version/version 守卫）；1/5/10×1000；独立用户避免锁竞争 | 未执行（等窗口） |
| P2-SJ | Stickers 发送/favorite grant context JSON P99 | `scripts/stickers_extra_perf.mjs` | 每 worker 10 个真实 sticker 上传+active favorite；sticker 文件消息 send（favorite basis，真实 Files reserve）与 `POST /v1/file-grants` 10 个 `sticker_favorite` context；1/5/10×1000 | 未执行（等窗口） |
| P2-P | Pin 其它端点 | `../20261217-class-a-perf/scripts/class_a_perf.mjs`（已扩展） | 新增 `A.rooms.detail.with_pin_fields`（GET /v1/rooms/{id} 校验 membership.pinned/preferences_version）与 `A.sync.v4.rooms_pin_page`（真实 BFF `/v1/sync` v4 token + rooms membership pin 字段）；与既有 send/invite/list/pin PUT 一起重跑 1/5/10×1000 | 未执行（等窗口） |
| P2-W | v4 2MiB worst page | 复用 `syncwave-rust/tests/fixture/g2_sync_worst_page_seed.mjs` + 新 `scripts/v4_worst_page_probe.mjs` | seed：100 真实群 × 8192B 控制字符消息；probe：真实 BFF limit=100 必须 502 `sync_response_too_large` 且无 token；有界 limit 成功且 token 为 v4.、含 `sticker_favorites` 页；记录字节/状态 | 未执行（等窗口；seed 脚本为 owner 既有，脚本/夹具不改） |
| P2-M | 100k real MinIO objects | `scripts/seed_files_objects.mjs`（真实 Files API 上传 seeding） | 支持 100k×1KiB 真实上传（并发/状态/吞吐/失败分母）；**GC/worker 吞吐/资源预算部分尚未构建运行**：需要临时/调优 Files worker（短 GC grace/reconcile horizon）或 owner 协调窗口，无法在当前 hold 期间安全执行；seeded 后还需独立 DB/MinIO 对象计数与 worker 扫描/删除耗时/连接/锁/对聊天影响观测 | seeder 已准备，未执行；GC 子项 blocked（见 §3） |
| P2-G | 包/启动/最终 exe 绑定 | `../20261217-final-window/live-baseline-final.txt`、`../20261217-live-baseline/capture_baseline.sh` | `/proc/1/exe` hash；新窗口前再采集；不 build | 已就绪 |

通用 wrapper：`scripts/run_node_perf.ps1 -ScriptRelative <repo-relative script> -Label <label> -WorkloadClass <class> -Samples 1000 -Tiers 1,5,10`（检查 electron.exe/Web 测试 runner、记录退出码/meta、启动只读 `lock_sampler_detail.sh`、日志在本目录 `logs/`）。新脚本读取 `PHASE2_SAMPLES/PHASE2_TIERS/PHASE2_ENFORCE`；bytes 脚本的样本默认 100（`PHASE2_BYTES_SAMPLES`，可另行设定）。

## 2. 计划执行命令（lead window + Web all-clear 后）

```text
# Files extra JSON
powershell.exe -NoProfile -ExecutionPolicy Bypass -File docs/engineering/evidence/wechat-im-parity/verification/phase2-20261217/scripts/run_node_perf.ps1 -ScriptRelative docs/engineering/evidence/wechat-im-parity/verification/phase2-20261217/scripts/files_extra_perf.mjs -Label phase2-files-extra -WorkloadClass A-independent-users-files-extra -Samples 1000 -Tiers 1,5,10
# Stickers extra JSON
powershell.exe ... run_node_perf.ps1 -ScriptRelative .../stickers_extra_perf.mjs -Label phase2-stickers-extra -WorkloadClass A-independent-users-stickers-extra -Samples 1000 -Tiers 1,5,10
# Pin other endpoints + existing class A (6 scenarios)
powershell.exe ... -File docs/engineering/evidence/wechat-im-parity/verification/20261217-class-a-perf/scripts/run_class_a_perf.ps1 -Label phase2-a-1 -Samples 1000 -Tiers 1,5,10
# Byte transfer (PHASE2_BYTES_SAMPLES default 100; heavy ~ several GB to MinIO; run isolated)
powershell.exe ... run_node_perf.ps1 -ScriptRelative .../files_bytes_perf.mjs -Label phase2-bytes -WorkloadClass byte-transfer -Samples 100 -Tiers 1,5,10
# v4 worst page
node syncwave-rust/tests/fixture/g2_sync_worst_page_seed.mjs > docs/.../phase2-20261217/logs/worst-page-seed.json
PHASE2_WORST_SEED_JSON=<abs path> node docs/.../phase2-20261217/scripts/v4_worst_page_probe.mjs > docs/.../phase2-20261217/logs/worst-page-probe.json
# 100k objects seed (long; run only if window enough)
PHASE2_SEED_COUNT=100000 PHASE2_SEED_SIZE=1024 PHASE2_SEED_CONCURRENCY=10 node docs/.../phase2-20261217/scripts/seed_files_objects.mjs > docs/.../phase2-20261217/logs/seed-100k.json
```

运行前：capture baseline（`capture_baseline.sh`，不改 live 配置）记录 `/proc/1/exe`、迁移、健康、行数、Outbox 状态；确认 Web 测试进程不存在（wrapper 会再检查）；每个执行后保留原始 exit/log/sampler，并在结束检查 Outbox/连接/健康回落。新测试数据（用户/房间/文件/收藏/消息）不清理；需记录 DB/MinIO 增量/磁盘。

## 3. 未执行/阻塞候选（当前）

1. **全部 live 执行（P2-B/FJ/SJ/P/W/100k）**：等待 lead 单独的 START（Web layout E2E all-clear 后）；不得在 Web live 测试期间执行。脚本仅做语法检查/包装检查，尚未针对 live 验证过，首次运行可能暴露脚本与真实契约差异，失败将保留并调查，不伪造。
2. **100k 真实 MinIO 对象 + Files GC/worker 吞吐/资源预算**：lead 已批准 100k 对象 seeding（项目自有 Files API 或隔离验证实例；数 GB 字节写入已授权；不得调优/重启 live Files worker 误删非 seed 文件、不得未经单独批准删除 live 数据）。seeder 脚本已准备、未执行；完整子项仍需要：(a) 100k 上传（预计较长，约 100MB+ 对象、显著 DB/file_references/存储增长；实测建立）；(b) 若安全 GC/worker 测量需要临时/调优 Files worker（短 GC grace/reconcile horizon）则使用隔离实例或由 owner 提供触发方式，不能影响 live 非 seed 文件；(c) 独立 MinIO/DB 对象计数与 worker 扫描/删除吞吐/连接/锁/对聊天影响核对。窗口内若无法安全隔离则 exact blocker 记录，不伪造。**当前 blocked（未 START/未执行）**。
3. **5MiB sticker/room_avatar 大小边界**：已离线生成合法真实 512x512 RGB 噪声 PNG（合法 tEXt padding）精确 5MiB / 5MiB+1（`fixtures/`，sha/manifest 记录）；byte 脚本已加入两类 purpose 各 20 接受+20 拒绝。**尚未 live 验证 fixture 解码/状态**；若 image crate 拒绝超大 ancillary chunk 或边界状态不同，保留真实结果并调查/调整 fixture（不改产品）。25MiB 通用边界按真实状态记录。
4. **Fault/restart 两轮矩阵**：lead 已批准项目自有容器范围（Identity/Collab/Files/Realtime/Router/Outbox/Redis/NATS/PG/MinIO），但必须在 Web layout E2E all-clear 与单独 START 后按 `FAULT-MATRIX-PLAN.md` 执行；当前未执行。
5. **范围裁决（lead）**：本项目最终验收在 BIGINT 当前基线；旧 UUID DB-rejection 日志因用户授权销毁而 **waived/unverified**；S7/P1 旧最终验收 **不执行/不宣称**（Phase 2 不跑 S7）。ID generator 1/5/10×100k 预算与 ID negative baseline 作为低风险验证候选：**当前 blocked**——仓库没有现成 ID budget/negative 脚本，直接做 Rust generator 基准需在隔离 CARGO_TARGET_DIR 构建/运行（不允许写共享 target）；本轮未构建/未执行，不伪造。见 `ID-BUDGET-NOTE.md`。
6. **最终独立验收**：由未参与实现的新独立 Agent 签署唯一 passed/failed/blocked；本 owner 不签最终结论。

## 4. 证据与纪律

新 attempt 证据保留在本目录（脚本/logs/退出码/meta/sampler/结果）；不覆盖 final-window/owner 证据；不修改产品代码/阈值/既有 owner 脚本；不 build/写共享 target；不提交/推送/归档；不触碰其它项目容器/端口/卷；不输出 token/grant/密码/DSN。任何子项失败/阻塞如实列入最终交接。
