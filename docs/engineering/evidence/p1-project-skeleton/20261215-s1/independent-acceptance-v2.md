# P1 项目骨架 S1 独立验收报告（第二轮 v2）

- 验收日期：2026-12-15（Asia/Shanghai），完成于 23:25 左右。
- 验收者：`s1-independent-acceptance-v2`（未参与本轮实现；首轮验收与本报告作者不同）。
- 范围：`p1-project-skeleton` 的 S0/S1 技术地基与 Electron Windows 桌面公共壳；不含 S2–S7 业务、生产部署/HA/容量、正式签名/安装器/自动更新。
- 被测分支/基线：`refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。被测版本是当前工作区未跟踪文件 + 证据目录 `file-manifest.sha256`（102 项，含源码、配置、锁文件和最终打包产物），不是仅 HEAD。
- **S1 结论：`passed`（通过）。**
- 首轮 `independent-acceptance.md` 的 B1–B5 均已独立复核关闭；未发现必需 `failed` 或 `blocked`。本报告不继承首轮结论，只以本轮原始证据、哈希复算、只读命令和代码检查为依据。
- 本报告只写验收结论；除本文件外未修改源码、规格、任务、测试、配置或既有证据，未停止任何服务/容器，未提交/推送/归档/切换分支。

## 1. 必然失败/阻塞

无。

在此之前需要明确两点：

- 首轮 B1–B5 中任何一项都不再构成阻塞，逐项核对见第 2 节。
- `tasks.md:37` 的 5.4 仍是未勾选状态；这是“等待独立验收结果”的任务本身，不是实现缺口。本报告即为独立复验结论，是否勾选由 lead 在接收本报告后处理，本次未改任务文件。

## 2. 旧 B1–B5 逐项关闭情况

| 首轮阻塞 | 复核结论 | 独立依据 |
|---|---|---|
| B1（K14 portable 无窗口/启动证据，tasks 4.4 未完成） | **已关闭** | `k14-portable-livepoll-final.txt:1-5` 记录从启动后立即 2 秒轮询，包装器与 `同频` 子进程出现并找到可见窗口 `28592:同频:同频 · 桌面技术预览`、`window_found=True`；`k14-portable-error-state.txt:1-10` 与 `portable-error-state.png` 证明便携版本地页面加载、三服务均 `unavailable`、3 处错误文案、`window.require=undefined`、窄 bridge 可用。另独立核对了便携运行时临时副本与解包产物哈希（见 3.4），证明运行的就是最终产物。`tasks.md:30` 的 4.4 已勾选。 |
| B2（K12 未覆盖 1/5/10 工作者与窗口内故障/取消） | **已关闭** | `k12v3-summary.json`：`duration_s=618.64`、三档 `tier_starts_s` 间隔各 200 秒、1/5/10 各服务尝试数 785/3905/7677，合计 37,101 次；`normal_bad=0`；窗口内真实 Redis 停启和 Realtime 优雅 stop/start（返回码均 0），Identity 777 次 degraded、Realtime 777 次 503 + 40 次在途连接中断；结束后三服务 ready 均 200/ok。前后各 5 次资源样本与窗口内 83 个样本存在且无取数错误。 |
| B3（K06 每依赖 ≥3 fixture、Realtime 必需 NATS 负向启动、真实探测次数） | **已关闭** | `k06-summary.txt:1-8` 八个启动失败计数全部 10/10（PG 错凭据/超时/拒绝端口；Redis 错凭据/拒绝端口；Realtime NATS 错凭据/超时/拒绝端口）；`k06-*-ready.json` 4 份均 10/10 符合 200/degraded（含 Redis/NATS 超时项真实显示 `status:"timeout"`）；`k06-probe-counts.txt:1-2` 对 10 次 ready 只计到 10 次 NATS TCP accept 与 10 条 PostgreSQL `SELECT 1`。按依赖类型统计均达到 ≥3 类 fixture，且拒绝/超时各有 ≥10 次。 |
| B4（K07 错误/取消后连接归还断言缺失） | **已关闭** | `tests/real_dependencies.rs:240-295` 新增真实 PG 测试：错误 SQL 后查询成功、max_connections=2 饱和后释放再获取、`pg_sleep(2)` 取消后查询成功并断言 `pool.size() <= 2`；`rust-tests-final.txt:64-71` 最终 5/5 通过，测试名包含 `postgres_sql_error_cancel_and_saturation_return_usable_connections`。 |
| B5（K13 证据包、版本/文档不一致、映射与原始命令缺失） | **已关闭（有非阻塞卫生建议）** | 见第 2.4 与第 4 节：build/pack 原始日志存在；Web 负向 fixture 保留且可独立重跑；idle 截图已修正；Requirement/Scenario 映射已补；Rust/Web README 解析器合同统一为严格校验；过期 manifest 在证据目录改名为 `source-manifest.obsolete-2120.json` 并明确退役；`file-manifest.sha256` 中文路径正确且 102/102 哈希匹配；`pnpm dev` 有普通用户临时 Electron 副本的启动/窗口/退出记录。 |

### 2.1 对 B1 的独立强化核对

- `final-artifacts.txt:1-3` 的 unpacked/asar 路径指向临时部署副本，但本报告逐项复算了 `syncwave-web/release/win-unpacked/同频.exe`、`syncwave-web/release/win-unpacked/resources/app.asar` 与 `syncwave-web/release/Syncwave-0.1.0-win-x64-preview.exe`，与 final-artifacts、`REPORT.md:74`、`file-manifest.sha256:65,84,94` 及临时部署副本**完全一致**，无冲突。
- `k14-portable-livepoll-final` 使用的临时便携副本 `%TEMP%\syncwave-portable-final-10751a...\Syncwave-...exe` 与最终 portable 同哈希 `a8070eba...`；便携启动后其 NSIS 解包目录 `%TEMP%\nshA232.tmp\7z-out` 中的 `同频.exe` 与 `resources\app.asar` 分别匹配最终 `e5dbfd1a...` 与 `d28b6dc6...`。
- `k14-portable-error-state` 使用的 `%TEMP%\syncwave-portable-cdp-050c...\Syncwave-...exe` 也与同一最终哈希 `a8070eba...` 一致；截图时间与日志一致。因此 portable 窗口与错误状态证据可绑定到最终产物，而不是旧构建或 unpacked 替代品。
- B1 仍存在轻量证据形式上的不足：livepoll 只保留约 6 秒的 4 个采样点，无进程退出码/WER 记录；这些不是冻结 K14 场景的必需条件，且本地页面/错误状态已由独立的 CDP 检查覆盖，故不构成阻塞。

### 2.2 对 B2 的独立算术

- `k12v3-summary.json:2-8`：`duration_s=618.64`，`tier_starts_s={1:18.14, 5:218.33, 10:418.42}`；按三档结束计算为 600 秒持续负载窗口。
- `k12v3-summary.json` 三档每服务尝试数：785 / 3905 / 7677，9 个层级合计 37,101 次；`normal_attempts` 合计 33,243，`normal_bad` 全部 0。
- 事件（`k12v3-summary.json:9-34`）：`stop_redis` 430.10s、`start_redis` 450.02s、`stop_realtime` 505.05s、`start_realtime` 507.50s，返回码均 0；Realtime 用 `docker stop -t 5` 停止。K12 中的“取消/退出”由 Realtime 停止导致在途连接中断（40 次 `network_error`）体现，K09 另有 3 轮真实在途 SIGTERM 证据。
- 资源：`k12v3-pre-resources.jsonl`/`k12v3-post-resources.jsonl` 各 5 条，`k12v3-resources.jsonl` 83 条，全部 `error=""`，无取数失败；应用 RSS 区间约 16.1–18.4 MiB（Identity/Collaboration）与 3.7–6.4 MiB（Realtime），窗口后无持续增长。
- 轻量证据观察（不阻塞）：`k12v3-summary.json` 的 `window_start=14:55:06Z` 与 `k12v3-pre-resources.jsonl` 的首条 `14:54:29Z`/elapsed 2.03 存在约 38 秒的墙钟/单调时基偏移（夹具中 `window_start` 在结束时用墙钟减 monotonic elapsed 计算）。`duration_s` 和 `tier_starts_s` 使用 monotonic，600 秒负载窗口与三档 200 秒仍成立；建议后续夹具统一时基记录 UTC 起点。

### 2.3 对 B3 的独立算术

- 启动负向：`k06-summary.txt:1-8` 共 8 项，每项均为 `10/10`。
- ready 负向：`k06-badredis-ready.json`、`k06-badnats-ready.json`、`k06-redis-timeout-ready.json`、`k06-nats-timeout-ready.json` 每份 `attempts=10, conforming=10`，实际 body 为 200/degraded；`k06-redis-timeout-body.json` 与 `k06-nats-timeout-body.json` 的对应检查项确为 `status:"timeout"`。
- 探测次数：`k06-probe-counts.txt:1-2` 为 `nats_blackhole_accepts_during_10_ready=10`、`postgres_select1_statements_during_10_ready=10`；对 10 次显式 ready 调用各只观察到 10 次对应依赖侧活动，无隐式重试证据。
- 依赖类型覆盖：PostgreSQL（错误凭据/黑盒超时/拒绝端口启动）、Redis（Realtime 必需错误凭据/拒绝端口，以及 Identity 可降级超时 ready）、NATS（Realtime 必需错误凭据/超时/拒绝端口启动）均达到每类型 ≥3 类 fixture、拒绝/超时各 ≥10 次。
- 范围说明：服务端计数直接覆盖 PostgreSQL 与 NATS；Redis 的单次/noRetry 仍主要依据受控 HTTP/adapter 测试，与首轮报告指出的 PG/NATS 计数缺口不同。

### 2.4 对 B5 细项的独立核对

1. **原始构建/pack 日志**：`web-build-final.txt`、`web-pack-dir-final.txt`、`web-pack-win-final.txt` 均存在，输出包含真实命令头、Vite 产物名、electron-builder 输出和最终签名跳过说明；当前 `dist/assets/index-B-avZJ6F.js`、`index-CskWAK38.css` 与日志产物一致。原始日志本身未显式写 `exit_code=0`，退出 0 来自 `REPORT.md:74` 声明及成功产物，属于非阻塞记录形式问题。
2. **保留的负向 fixture**：`syncwave-web/tests/fixtures/negative-baseline.test.mjs` 在仓库中，引用真实 `electron/main.ts` 的错误 CSP hash 断言；本报告独立执行 `node --test tests/fixtures/negative-baseline.test.mjs` 得到退出 1（预期失败），证明规则可真实失败且未被正常测试 glob 吞并。
3. **idle 截图**：`screenshots/desktop-960-idle.png`、`desktop-1280-idle.png`、`desktop-1440-idle.png` 均显示三张卡片“未检查”，已修复首轮 `desktop-1280-idle`/`desktop-1440-idle` 被后续状态覆盖的问题；当前 E2E 代码在状态变更前依次抓取三尺寸 idle（`tests/electron.e2e.mjs:67-73`）。
4. **Requirement/Scenario 映射**：`REPORT.md:97-109` 已补 9 行覆盖表，包含构建、健康、依赖故障、配置/隔离、生命周期、Electron 状态/可访问性/权限/打包等 Requirements/Scenarios；本报告第 5 节给出独立重排的映射。表中“阶段范围/独立证据”行仍引用首轮 `independent-acceptance.md`，建议后续归档时改为引用本 v2 报告；不构成阻塞。
5. **README 解析器严格合同**：`syncwave-rust/README.md:43` 与 `syncwave-web/README.md:36` 已统一为“S1 严格校验依赖字段集合与 required 布尔值，不把未知 extra 字段或空 checks 当作正常”；`electron/health-policy.mjs:32-60` 的实现与文档一致，无首轮所指的前向兼容冲突。
6. **过期 source-manifest 退役**：证据目录已无 `source-manifest.json`，旧副本改名为 `source-manifest.obsolete-2120.json`；`REPORT.md:87,95` 明确说明其不再作为最终绑定。仍有一个同哈希旧副本留在 `syncwave-web/test-results/source-manifest.json`（自测输出目录），未被最终证据或 manifest 引用；属非阻塞卫生项。
7. **file-manifest 编码与最终哈希**：`file-manifest.sha256:94` 使用真实中文文件名 `syncwave-web/release/win-unpacked/同频.exe`；本报告逐项解析并复算 102 项，`ok=102, bad=0, missing=0`。
8. **`pnpm dev` 普通目录 Electron 记录**：`dev-launch-final.txt` 显示 `node scripts/dev.mjs` 启动日志；`dev-launch-observation.txt` 记录 `pnpm --dir syncwave-web dev`、使用普通用户临时 Electron 副本、窗口观测 true（PID 3396，非零 window handle）、关闭后退出 0。`%TEMP%` 中两个 `syncwave-dev-electron-*` 目录创建于 23:06:00/08，与 23:06:10 的启动日志时间线一致。该记录是人工整理而非完整原始脚本输出，且本次未重跑（避免写入 dist-electron），但首轮“没有执行证据”的缺口已补上；属非阻塞记录形式问题。

## 3. 本轮实际执行的独立核验

### 3.1 命令与结果

| 检查 | 命令（必要时说明运行位置） | 结果/退出码 |
|---|---|---|
| OpenSpec 严格校验 | `openspec validate p1-project-skeleton --strict` | 退出 0：`Change 'p1-project-skeleton' is valid`；CLI 1.13.1 |
| Rust 配置/构建/集成日志复核 | 读取 `rust-tests-final.txt`、`k06-*`、`k09-graceful.txt` 等；未重跑 cargo | 日志显示 `fmt_rc=0`、`build_rc=0`、`clippy_rc=0`、`test_rc=0`、`integration_rc=0`；集成 5/5 |
| Web 类型检查 | `pnpm --dir syncwave-web typecheck` | 退出 0 |
| Web lint | `pnpm --dir syncwave-web lint` | 退出 0（`eslint . --max-warnings 0`） |
| Web 单元/契约测试 | `pnpm --dir syncwave-web test` | 退出 0，9/9 通过（health-policy 6、security 3） |
| Web 负向基线 | 在 `syncwave-web` 下 `node --test tests/fixtures/negative-baseline.test.mjs` | 退出 1（预期失败，规则可真实失败） |
| 相对链接 | 扫描 `AGENTS.md`、两个 README、`docs/**/*.md`、当前 change 的 Markdown 相对链接 | 26 个 Markdown 文件（含本报告）、166 个相对链接、0 个不可解析 |
| WSL Docker/Compose | `wsl -d Ubuntu-22.04 -- docker version`；`docker compose version`；`docker ps`；`docker compose ... config -q`（fixture project） | 退出 0；Docker Server 29.8.1，Compose v5.5.1；`syncwave-s1-20261215` 的 3 应用 + 3 依赖容器均为 Up；config 校验成功 |
| 当前真实健康 | 读取 `http://127.0.0.1:17001/17002/17003/health/live`、`/health/ready` | 6/6 HTTP 200；三个 ready 均 `status:"ok"`，检查项为 Identity PG/Redis、Collaboration PG/NATS、Realtime Redis/NATS |
| K04 当前版本独立复测 | 以 `syncwave-rust/tests/fixture/health_probe.py` 对当前三服务执行 3 服务 × live/ready × workers 1/5/10，每项 attempts=20 | 18 组全部退出 0；每组 attempts=20、conforming=20，0 失败；详见 3.2 |
| K04 归档文件检查 | 解析 `health-*.json` 18 份 + 文件时间 | 18/18 均 `attempts=20, conforming=20`；归档文件 mtime 22:04:34–37，早于 `health.rs` 22:06:42 的修复，本报告以 3.1 当前服务复测补强 |
| K05 矩阵算术 | 解析 54 份 `k05-*.json` 并核对服务/依赖/故障/恢复矩阵 | 54/54 均 `attempts=10, conforming=10`；矩阵不匹配 0；服务覆盖 identity/collaboration/realtime |
| K06 算术 | 解析 `k06-*-ready.json`、`k06-summary.txt`、`k06-probe-counts.txt` | 4 份 ready 均 10/10；summary 8 行均 10/10；探测计数 PG=10、NATS=10 |
| K09 算术 | 解析 `k09-graceful.txt` | 9 行全部 `stop_rc=0`、退出状态 `exited`、OOM=`false`、`responses=20` |
| K12 算术 | 解析 `k12v3-summary.json` 及 pre/post/window 资源 JSONL | `duration_s=618.64`、总尝试 37,101、`normal_bad=0`、pre/post 各 5、窗口样本 83、事件 4、返回码均 0；详见 2.2 |
| K14 证据/哈希 | 复算 release、final-artifacts、manifest、临时部署副本、便携临时副本及解包产物哈希；读取 livepoll/error-state/screenshot | 全部一致，见 3.4；portable 日志 `window_found=True`、`portable_error_state=verified` |
| Git 基线 | 清除进程内冲突的 `GIT_CONFIG_COUNT` 环境后执行 `git rev-parse HEAD`、`git branch --show-current`、`git status --short` | HEAD `ea69b4ca...`，分支 `refactor`；工作区包含未跟踪的 `syncwave-rust/`、`syncwave-web/`、`docs/`、`openspec/`、`AGENTS.md` 等 |
| 文件 manifest | 解析 `file-manifest.sha256` 并逐文件 SHA-256 | 102/102 匹配，缺失 0；manifest 自身 SHA-256 `5aba5b47...` |

### 3.2 K04 当前版本复测（补充首轮归档的时间绑定）

本次在**当前运行的三服务**上直接执行 `health_probe.py`，不写任何 fixture 文件（只读 GET + 结果汇总写入本报告）。当前三服务容器的启动信息显示：Identity/Collaboration 于 14:07:10Z/14:07:11Z 启动、Realtime 于 15:03:27Z 启动（均在 `health.rs` 22:06:42 本地时间修复之后；Realtime 启动时间与 K12v3 的 start_realtime 事件时间相符）。18 组结果：

| 服务 | endpoint | workers=1 | workers=5 | workers=10 |
|---|---|---:|---:|---:|
| identity | live | 20/20 | 20/20 | 20/20 |
| identity | ready | 20/20 | 20/20 | 20/20 |
| collaboration | live | 20/20 | 20/20 | 20/20 |
| collaboration | ready | 20/20 | 20/20 | 20/20 |
| realtime | live | 20/20 | 20/20 | 20/20 |
| realtime | ready | 20/20 | 20/20 | 20/20 |

18 组均 `attempts=20`、`conforming=20`、进程退出码 0；该结果补足了归档 `health-*.json` 早于最终 `health.rs` 修复的版本绑定问题。归档 K04 文件仍需由实现方在后续归档时以当前最终版本重存一次，以保持文件级版本一致；本报告已独立验证最终运行行为。

### 3.3 证据算术明细

- K05 各依赖失联矩阵与 `REPORT.md:48-52` 一致：Redis 失联时 Identity 200/degraded、Collaboration 200/ok、Realtime 503/unavailable；NATS 失联时 Identity 200/ok、Collaboration 200/degraded、Realtime 503/unavailable；PostgreSQL 失联时 Identity/Collaboration 503/unavailable、Realtime 200/ok；恢复后三服务均 200/ok。
- K06 ready 文件的实际 body 中：Identity 的 postgres=ok/required、Redis=timeout/unavailable/required:false；Collaboration 的 postgres=ok/required、NATS=timeout/unavailable/required:false；未出现把可降级失败伪装为 ok。
- K09 9 行覆盖 3 轮 × 3 服务，每轮 `responses=20`，退出状态 `exited|0|false`，无 OOM 标记。
- K12 的 `post_window_ready` 三项均 200/ok。

### 3.4 最终产物与哈希（SHA-256）

| 产物 | 字节数 | SHA-256 |
|---|---:|---|
| `syncwave-web/release/win-unpacked/resources/app.asar` | 50,551,629 | `d28b6dc61b3bf5f4a6d29ddc8e2c76a20631edbfc30b2c5c907cafdae6d20a1f` |
| `syncwave-web/release/win-unpacked/同频.exe` | 250,777,088 | `e5dbfd1a541151c0a7b0e10e000beaee2767b02f188658e331b6bf41db5c015d` |
| `syncwave-web/release/Syncwave-0.1.0-win-x64-preview.exe` | 112,928,563 | `a8070eba52295b1e2a33fe919a6411f0b7208b76c209fb92a2debe4d9e2d5419` |

- `final-artifacts.txt:1-2` 所记录的 `%TEMP%\syncwave-desktop-final-21ca58b82dc0463d863c29988f514c20` 部署副本，与上表 unpacked exe/asar 哈希一致。
- `final-artifacts.txt:3` 的 release portable 与上表一致；便携运行时临时副本与解包后的 exe/asar 也分别匹配上表。
- key 源码哈希（SHA-256）：`electron/main.ts` `5c307184...`、`preload.ts` `d268fb42...`、`health-policy.mjs` `3bbe2e51...`、`src/app/desktop-shell.tsx` `7691e22c...`、`src/styles.css` `3cf87f8c...`、`package.json` `b2e6d5b5...`、`pnpm-lock.yaml` `57ae9e48...`、`tests/electron.e2e.mjs` `1b0bac0d...`、`platform/src/health.rs` `2597ba7c...`、`server.rs` `f9fe6993...`、`config.rs` `f7d377c4...`、`tests/real_dependencies.rs` `a4ccfe89...`。
- `file-manifest.sha256` 自身 SHA-256 `5aba5b47f518cfcd7bf3f38ee166bfc5fa3485573f5586ae1f605f240feabc6c`，共 102 项。

## 4. K 项独立判定

| K 项 | 判定 | 主要依据 |
|---|---|---|
| K01 构建/静态边界 | 通过 | `rust-tests-final.txt` 的 fmt/build/clippy/test 全部 rc=0；当前 Web typecheck/lint/test 独立通过；build/pack 原始日志与 dist 产物一致。未重跑 cargo/pack。 |
| K02 测试注册/失败基线 | 通过 | Rust 失败基线脚本和日志（rc=101）；Web 负向 fixture 保留，本报告独立执行得到非零退出 1。 |
| K03 配置错误/脱敏 | 通过 | `k03-config-real.txt` 三种真实进程失败（缺 env/非法 bind/跨 owner URL）退出 1，安全固定错误码。 |
| K04 正常 live/ready | 通过 | 归档 18 份 20/20 + 本报告对当前最终运行服务的 18 组 20/20 独立复测（见 3.2）。 |
| K05 依赖失联/恢复 | 通过 | 54 份 10/10、两轮、三依赖矩阵与 live 行为一致。 |
| K06 错凭据/超时/noRetry | 通过 | 每依赖 ≥3 类 fixture；拒绝/超时 ≥10 次；Realtime NATS 必需启动负向 10/10；PG/NATS 真实探测计数 10 次对 10 次 ready。 |
| K07 PG 角色/资源 | 通过 | 真实 metadata/跨库/管理员拒绝/池上限 1/5/10 旧测试 + 新增 SQL 错误/饱和/取消后可用连接测试，最终 5/5。 |
| K08 真实依赖/夹具 | 通过 | 集成测试覆盖 PG/Redis/Core NATS/JetStream 文件持久与错误凭据；JetStream 本地重启两轮各 20 条持久消息 double ACK 并只清理自身 stream。 |
| K09 启停/优雅退出 | 通过 | 9 行真实停止信号、20 个在途响应、退出码 0、无 OOM。 |
| K10 桌面真实状态/无假业务 | 通过 | 最终 `web-e2e-final.txt` 2/2；`packaged-contract.json` 打包态、三尺寸、五状态、HTTP 次数无重试、非法 ID/来源拒绝；`real-backend-electron-final.txt` 真实后端只覆盖 ok 状态（见第 6 节）。 |
| K11 可访问性/窗口 | 通过 | E2E 断言对比度 ≥4.5:1（打包态 9 组报告最低约 6.34）、焦点归还、键盘、窗口控制、无整页溢出、reduced motion；idle 截图已修正。 |
| K12 持续运行/资源回落 | 通过 | `k12v3` 600 秒负载窗口、1/5/10 档、窗口内真实故障与 Realtime 停启、正常阶段 0 坏样本、前后资源取样。 |
| K13 文档/独立验收 | 通过 | README/命令/版本/哈希/映射/负向 fixture/严格解析器合同/过期 manifest 退役/`file-manifest` 均已核对；项目自身验收报告仍是摘要，本 v2 报告为最新独立结论。 |
| K14 Windows 打包/离线启动 | 通过 | unpacked 最终产物 E2E + portable 最终产物真实窗口与本地错误状态；最终产物哈希与 manifest/final-artifacts 一致；tasks 4.4 已勾选。 |

## 5. Requirement/Scenario 独立映射

| Spec Requirement / Scenario | 独立核查结论 |
|---|---|
| 工程骨架可重现构建/验证；工具/依赖不可用如实 blocked | K01/K02/K13 原始日志与当前 Web 独立命令通过；实现环境具备 WSL/Docker/真实依赖，未用 mock 替代；Dockerfile 镜像构建未被宣称通过（见第 6 节）。 |
| 正常健康一次完成 | K04 18 份 + 本报告当前服务 18 组 20/20；K06 探测次数 10 对 10；代码 ready 每依赖一次探测。 |
| 运行中依赖失联恢复、不误报 | K05 54 份 10/10 两轮；live 在依赖失联时保持 200；恢复后 200/ok。 |
| 缺失配置/错误凭据、脱敏与隔离 | K03 三种启动失败退出 1；K06 错凭据/超时安全错误；K07 真实跨库/管理员拒绝；日志/响应未泄露 DSN/密码。 |
| 服务角色越库被拒绝 | K07 真实 PG metadata、跨库连接拒绝、非超级用户、Realtime 无 PG；K07 集成测试 5/5。 |
| 本地真实依赖夹具基础功能 | K08 JetStream 文件持久/两轮重启 20 条；集成测试真实 Redis/Core NATS/JetStream。 |
| 夹具不污染遗留环境 | Compose project 独立、仅本 project 容器/卷/随机资源；本轮未停止他人容器、未清卷（本报告仅读取）。 |
| 生命周期：在途退出/取消 | K09 3 轮 × 3 服务真实停止与 20 个在途响应；K12 Realtime 停止时 40 次在途网络中断。 |
| 连续运行与故障取消后资源回落 | K12v3：1/5/10、600 秒负载、正常阶段合计 33,243 次正常尝试 0 坏样本；前后 5 次资源取样，RSS 未持续增长。 |
| Electron 真实状态/无假业务 | 桌面壳只显示导航、搜索、真实空态、三项服务状态、必要设置/检查；无假登录/会话/消息/头像/业务成功；Message/Bubble/Avatar 未填数据。 |
| 用户检查服务状态 | 打包态 E2E 五状态、每次点击一次 HTTP、busy 不排队、无 retry；真实后端 ok 状态另验；503/degraded/unavailable 通过受控 HTTP fixture 与 Rust 故障证据分层覆盖。 |
| 两视口/键盘操作与可访问性 | 960×640、1280×800、1440×900 真实 Electron 窗口；对比度、焦点、键盘、窗口控制、reduced motion、无整页溢出通过；390 未验（见第 6 节）。 |
| 桌面 IPC/页面权限受控 | CSP 无 unsafe-inline/eval、仅固定 Radix CSS hash；nodeIntegration=false、contextIsolation/sandbox/webSecurity=true；非可信 frame/第二窗口/非法 ID/导航/新窗口/权限拒绝测试通过。 |
| Windows 打包与离线壳启动 | 最终 unpacked/portable 产物哈希一致；便携最终产物可见窗口、本地页面错误状态、Node 隔离、窄 bridge 可用；无 Vite server。 |
| 阶段范围/独立证据/无假业务空表 | 无业务 API、无业务表/迁移/Outbox/Worker；本 v2 报告为独立结论；旧 k12/k12v2 过程噪声已标注不用于通过；未授权后续阶段。 |
| 后续业务尚未进入范围 | 未发现注册/登录/房间/消息/同步等业务路由或假页面；未实现路由返回 404；S2–S7 不在本轮。 |

## 6. UI 合同核查

### 6.1 已核实

- `src/shared/ui/` 中存在官方 shadcn/Radix 组件源码：`Button`（`@radix-ui/react-slot`）、`Dialog`（`@radix-ui/react-dialog`）、`Input`、`Badge`、`Label`、`Separator`、`Card`、`Alert`、`Empty`、`ScrollArea`、`Message`、`Bubble`、`Avatar`（`radix-ui`）；`components.json` 为 new-york/Radix、CSS 指向 `src/styles.css`。
- `desktop-shell.tsx` 在真实页面使用 `Button`、`Input`、`Card`（含 Header/Content/Footer/Action）、`Alert`、`Empty`、`Label`、`Separator`、`Dialog`（Trigger/Content/Title/Description/Close/Footer）；没有手写 `<dialog>` 或自造同名基础控件。
- 颜色：`src/styles.css` 是 shadcn 中性 OKLCH 语义 token 主题（74 行，含 `@theme inline`、reduced-motion 最小规则），`src/` 内未匹配到自定义 hex 色板、渐变或大段视觉覆盖 CSS。所有组件类使用 `bg-*`/`text-*`/`border-*`/`ring-*` 等语义 token。
- `Message`、`Bubble`、`Avatar` 已按官方组件结构安装并被安全测试引用，但当前 S1 页面未导入/未填充任何样例消息或头像。
- 界面只包含：标题栏（最小化/最大化/关闭 + 拖动区）、导航（消息/禁用联系人/设置）、会话栏（标题“消息”、禁用搜索、真实空态“暂无会话”）、主区和设置（版本、只读端点）；未发现登录、假账号、假会话、假消息、业务成功提示、技术预览免责声明堆叠、阶段徽标或页脚口号。主区仅有一行欢迎文案“新的连接，从同频开始。”（`desktop-shell.tsx:126`），没有附加解释；D04 主内容包含欢迎语，当前仅保留这一行；若后续要按“只保留导航/搜索/空态/状态/操作”的最严格字面理解继续收敛，可将该行改为中性标题或移入品牌位置，但不影响当前 S1 通过。
- `electron/main.ts:56` 的 `backgroundColor: '#F5F7FA'` 是原生窗口加载前的背景色，不在 renderer 页面或 shadcn 色板内；renderer 主题仍为纯语义 token。若要求全部视觉值都来自 token，可作为后续整理项，不构成 S1 失败。
- 安全：`electron/main.ts` 与 `preload.ts` 满足 nodeIntegration=false、contextIsolation=true、sandbox=true、webSecurity=true；窄 IPC 校验本窗口可信主 frame/URL/参数，固定服务 ID、固定 loopback 端点；健康请求一次 GET、2 秒 deadline、16 KiB 限制、无重定向/重试/自动 retry；CSP 无 unsafe-inline/eval，仅白名单固定 Radix scroll-lock CSS hash；权限/新窗口/导航/webview 拒绝。`tests/security.test.mjs` 的 3 项均通过（`pnpm test` 共 9/9），且已由本报告重跑。
- 最终 E2E：`web-e2e-final.txt` 2/2，`packaged-contract.json` 中 `metadata.packaged=true`、Electron 45.7.0、三个尺寸、9 组对比度报告最低约 6.34、`consoleErrors=0`；实际状态截图已检查（idle 为未检查，unavailable 为三张不可用卡）。`real-backend-electron-final.txt` 真实后端仅 ok 状态。

### 6.2 非阻塞观察

- 未使用 Zustand；当前只需两个本地弹窗/错误状态，用 React `useState`，未建立第二正式实体 store。若后续 S2 要求将弹窗/连接展示统一放入 Zustand，再按合同接入，不构成本次 S1 失败。
- `Message`/`Bubble`/`Avatar` 未在 S1 页面使用，符合“不填假消息”的要求；这也意味着当前没有对消息组件的视觉回归，留待真实消息阶段。
- 旧 `screenshots/desktop-settings.png`（21:25，早期版本）仍留在截图目录中，而最终证据使用 `desktop-settings-960/1280/1440.png`；建议后续归档时移除或标注旧件，避免误读。

## 7. 未验证/范围外但已如实标注

- **Dockerfile 镜像构建/运行**：未执行；`syncwave-rust/README.md:141` 明确为可选部署骨架、不属于 S1 K01–K14 门禁，REPORT 也未宣称通过。本次不将其作为 S1 failed 理由。
- **390px renderer 开发视口**：未验证；桌面合同和验收计划把它列为 renderer 开发检查，不承诺原生窗口 390。
- **真实后端在 Electron 内覆盖 degraded/503/不可达**：未验证；最终真实后端 Electron 证据只覆盖三服务 ok，且 `real-backend-electron-final.txt` 未记录该次测试所用可执行文件路径/环境变量，无法仅凭该日志独立绑定到最终打包产物；这些状态由受控 HTTP fixture（Electron 合同测试）和 Rust 真实故障矩阵（K05/K06）分层覆盖，报告已如实说明。K10 的必验状态与真实 Rust 状态均有独立证据，故本项不构成阻塞。
- **正式签名/安装器/自动更新/多 OS/发布**：未构建、未验证，明确为未签名开发预览；portable 的临时解包启动器不等于正式安装器。
- **生产部署/HA/容量/SLO/备份恢复/迁移回滚**：不在 S1；K12 只证明该本地 10 分钟观察窗口，不宣称生产容量或 HA。
- **本轮未重跑**：cargo fmt/build/clippy/test、真实依赖集成、K05/K06/K08/K09/K12 夹具、Electron E2E、pack:dir/pack:win、portable 启动、`pnpm dev`、`pnpm build`。原因是验收约束禁止修改源码/生成物和证据，且不得启动新的打包或停止服务；对这些项采用原始日志/产物哈希/临时副本哈希绑定核对。K04 是唯一因归档文件版本时间早于最终修复而由本报告补充独立当前服务复测的项。

## 8. 被测版本与关键哈希

- 工作区：`C:\Project\开发项目\devSphere`；分支 `refactor`；HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。
- 最终清单：`docs/engineering/evidence/p1-project-skeleton/20261215-s1/file-manifest.sha256`（102 项，已逐项核对通过）。
- 最终产物：见 3.4（app.asar/同频.exe/portable 三份，与 final-artifacts、REPORT、release、临时部署副本及便携解包产物一致）。
- 证据目录关键更新文件：`k14-portable-livepoll-final.txt`、`k14-portable-error-state.txt`、`portable-error-state.png`、`k12v3-summary.json`/`k12v3-*resources*`、`k06-summary.txt`、`k06-probe-counts.txt`、`rust-tests-final.txt`、`web-build-final.txt`、`web-pack-dir-final.txt`、`web-pack-win-final.txt`、`web-e2e-final.txt`、`final-artifacts.txt`、`file-manifest.sha256`。

## 9. 剩余非阻塞卫生项和建议（不改变通过结论）

1. 归档 K04 的 18 份 `health-*.json` 生成于最终 `health.rs` 修复之前；本报告已在最终运行服务上独立重测 18 组 20/20。建议后续把本次（或下一次）最终版本 K04 明细 JSON 正式归档，保持文件级版本绑定。
2. Web `build/pack` 原始日志没有显式 `exit_code=0` 行；建议在日志尾部追加退出码，减少 K13 证据形式争议。
3. K12v3 夹具的 `window_start` 墙钟计算与 monotonic elapsed 存在约 38 秒偏移；建议固定同一时基记录 UTC 起点和事件墙钟。
4. `k14-portable-livepoll-final.txt` 只有 4 个 2 秒采样点且不含进程退出码/WER；建议后续把启动参数/产物路径/哈希、包装器和子进程 PID/窗口信息、退出状态写入同一日志。
5. `tests/fixture/portable-cdp-check.cjs` 的 mtime（23:13:27）晚于其生成的 `k14-portable-error-state.txt`（23:12:38）；当前脚本输出与日志一致且便携产物哈希链完整，但未来应在证据日志中记录脚本/产物版本。
6. `syncwave-web/test-results/source-manifest.json` 与 `screenshots/desktop-settings.png` 是早期旧件，建议退出验收包或明确标记，避免与最终证据混淆。
7. `REPORT.md:97-109` 映射表的“独立证据”行仍引用首轮 blocked 报告；本轮以本 v2 报告为准，建议 lead 在归档/整合时同步引用本报告。

## 10. 最终结论与授权边界

- **S1 结论：`passed`。**
- 首轮 B1–B5 全部关闭；无必需 `failed`/`blocked`；已验证项不能扩展为 S2–S7 业务、生产部署、HA/容量、正式签名/安装器/自动更新的验收。
- **本报告不授权**提交、合并、推送、发布、归档、停止服务、清理卷或进行后续 S2–S7 Apply；这些仍需明确授权。后续阶段（如 S2 Identity）必须先完成自己的 OpenSpec/设计冻结/验收计划，并按新的明确请求进入。
- 建议 lead 在接收本报告后：更新 `tasks.md` 5.4 的流程状态、在最终证据包中归档一份最终版本 K04 明细 JSON，并按需要修正 REPORT 映射表对首轮报告的引用。上述为文档卫生项，不影响本报告对当前 S1 版本的 `passed` 判定。
