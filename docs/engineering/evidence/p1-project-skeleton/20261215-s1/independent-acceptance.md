# P1 项目骨架 S1 独立验收报告

- 验收日期：2026-12-15（Asia/Shanghai）。
- 验收者：`s1-independent-acceptance`（未参与本轮实现）。
- 范围：`p1-project-skeleton` 的 S0/S1 技术地基与 Electron Windows 桌面公共壳；不含 S2–S7 业务、生产部署、HA/容量、签名发布。
- 被测分支/基线：`refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；本轮新增工程和文档大量为未跟踪工作区文件，不能只看 HEAD。
- **S1 结论：`blocked`（不通过）。** 必需门禁 K14 的 portable 离线启动没有有效通过证据；另有 K12、K06、K07、K13 的冻结预算或证据完整性缺口。已通过的项不能抵消这些阻塞。
- 本报告只写验收结论和复核记录；除本报告外，未修改源码、文档、规格、任务、测试、配置，未停止任何服务/容器，未提交、推送、归档或切换分支。

## 1. 必然阻塞项

### B1（K14，主阻塞）：portable 离线启动必需门禁未取得有效证据，tasks 4.4 仍未完成

- 冻结依据：spec 的 Windows 打包/离线启动场景要求应用显示本地桌面壳（`openspec/changes/p1-project-skeleton/specs/project-skeleton/spec.md:102-105`）；验收计划 K14 要求“两产物构建/启动，packaged真实Electron smoke”（`docs/engineering/p1-skeleton-acceptance-plan.md:86`）；任务 4.4 仍为未勾选（`openspec/changes/p1-project-skeleton/tasks.md:30`）；S1 `passed` 要求 K01–K14 全部有效（`docs/engineering/p1-skeleton-acceptance-plan.md:145-149`）。
- 现有证据：unpacked 产物确实通过了最终打包态真实 Electron 合同测试（见第 3 节）；但 portable 只有 `k14-portable-launch.txt:1-6` 和 `k14-portable-launch-long.txt:1-12`：前者只记录 portable 启动器进程、`window_detected=false`，后者从 22:17:41 到 22:19:31 每 10 秒记录 `window=False`。
- **独立复核发现的问题（不自动接受实现者的“portable blocked”说法）**：
  - 临时启动脚本（`C:\Users\殊途\AppData\Local\Temp\syncwave-portable-long-68b9a6911172416988bbc0608056f4c5\launch.cjs`）是 `spawn(...)` 后 `setTimeout(..., 125000)`；该临时目录创建时间为 22:15:35，而长日志第一次采样从 22:17:41 才开始的，正好晚于 125 秒。因此长日志没有观察 portable 启动后的初始窗口阶段。
  - 现场残留的 `C:\Users\殊途\AppData\Local\Temp\nsbD222.tmp\7z-out\同频.exe` 长度 250,777,088 B，与最终 unpacked exe 一致，位于 22:13:44 生成的解包目录中（文件保留 22:10:06 的归档时间），说明 portable 的 NSIS 包装器确实解包出了应用。`C:\Users\殊途\AppData\Roaming\syncwave-desktop\Code Cache\electron-preload` 与 `GrShaderCache` 在 22:15:52/22:15:56 有写入，说明 Electron 已进入 preload/GPU 启动阶段。
  - `k14-portable-launch.txt` 观察到的进程名是 portable 包装器 `Syncwave-0.1.0-win-x64-preview.exe`、窗口句柄 0；它没有记录解包子进程 `同频.exe` 的进程树，也没有记录窗口穷举规则。现有日志不能证明“应用未启动”或“完全没有窗口”，但也不能证明窗口显示和本地壳加载通过。
- 结论：K14 portable 仍是**未验证的必需门禁**。unpacked 通过不能替代 portable（`syncwave-web/README.md:86`；`REPORT.md:73`）；在补齐有效窗口证据或证实并修复 portable 启动缺陷之前，S1 不能 `passed`。
- 最小复核/重跑：
  1. 从普通用户可控目录启动 portable，不信任 `Test-Path`/短时 `MainWindowHandle` 单点采样；等待解包完成，同时记录 portable 包装器和 `同频.exe` 子进程。
  2. 至少在应用进程出现后持续观察 ≥30–60 秒，记录所有可见顶层窗口的 PID、标题、HWND、尺寸、截图及 `document` 加载状态；确认未启动 Vite server、未使用 devserver。
  3. 记录进程退出码、stdout/stderr、Windows 应用崩溃/WER 事件；分别验证后端可用与不可用文案。
  4. 若仍无窗口，K14 应按行为不符判 `failed`；若窗口正常，再更新 portable 证据并重新独立验收。不能以 unpacked 结果替代。

### B2：K12 的 10 分钟窗口没有覆盖冻结的 1/5/10 工作者档及故障/取消

- 冻结依据：`openspec/.../spec.md:76-79` 要求在声明观察窗口执行 1/5/10 工作者健康检查和故障/取消；验收计划 K12 的预算明确要求 1/5/10 工作者档和前后各 5 次资源取样（`docs/engineering/p1-skeleton-acceptance-plan.md:84`）。
- 证据事实：`k12-sustained-samples.jsonl` 有 61 个样本，跨度约 12.25 分钟，61 个样本的三个服务 ready 均为 200/ok，资源范围与 `REPORT.md:62` 一致；但样本结构只有 `iteration/resources/ready`，没有 `workers`、并发、故障或取消字段。请求计数每样本只增加约 2 次，符合单次检查/指标的形态，不是 1/5/10 并发负载。
- K04 的 1/5/10 档是每个短时间 20 次调用（`health-*.json`），绑定的是不同测试窗口，不能把它记作 K12 的 10 分钟并发/故障观察。
- 结论：K12 的 10 分钟资源观察本身有效，但必需场景/预算不完整，属于阻塞性证据缺口。
- 重跑：在同一或等价隔离环境进行 ≥10 分钟观察，分别覆盖 1/5/10 持续工作者，并在窗口内包含至少一次依赖故障和一次在途取消/退出；按档位记录成功分母、错误、资源、池状态和恢复后基线。

### B3：K06 未满足冻结的“每依赖类型 ≥3 fixture”预算，且缺少 Realtime 必需 NATS 的负向启动证据

- 冻结依据：K06 最低预算为“每依赖类型≥3fixture，拒绝/超时各至少10次”（`docs/engineering/p1-skeleton-acceptance-plan.md:78`）；`spec.md:43-51` 要求必需依赖错误凭据启动失败、可降级依赖明确 degraded。
- 证据事实：
  - `k06-summary.txt:1-3` 只有 PG 错误凭据、Redis 错误凭据、PG 黑盒超时三类必需启动负向；没有 Realtime 必需 NATS 的错误凭据启动，也没有 Realtime 必需 NATS 的黑盒超时启动。
  - 可降级 ready 证据有 Redis/NATS 各错凭据/超时 10/10（4 份 `k06-*-ready.json`），但按依赖类型统计，PG 只有 2 类 fixture（identity 错凭据启动、identity PG 超时启动），NATS 只有 2 类（Collaboration 错凭据/超时），均少于每类型 3 类。
  - 现有证据主要用 HTTP 请求次数代表“一次探测”；除 Redis 受控适配器测试外，没有真实 PG/NATS 探测次数的服务端计数证据。
- 最小重跑：补充 Realtime 必需 NATS 错凭据/不可达的启动负向各 10 次；补齐 PG/NATS 的第三类 fixture；为真实依赖探测保留每次 ready 的探测次数/连接计数证据。所有失败仍需保留在分母中。

### B4：K07 的“错误/取消后连接归还”及真实探测次数仍缺证据

- 冻结依据：K07 的断言包含“取消/错误后连接归还”，预算为正/负各 10 次及池饱和 1/5/10（`docs/engineering/p1-skeleton-acceptance-plan.md:79`）。
- 证据事实：`syncwave-rust/crates/platform/tests/real_dependencies.rs:40-59` 验证了 metadata、跨库连接拒绝、每 worker 20 次查询和池大小上限；`real_dependencies.rs:81-84` 只做了 `acquire` 后立即 `drop` 并断言 `num_idle > 0`。没有 SQL 错误、查询取消、超时或池饱和后的连接归还/复用断言。
- 结论：业务库正/负次数与并发档有证据，但冻结的取消/错误后归还断言缺失。
- 最小重跑：在真实 PostgreSQL 上分别注入 SQL 错误、取消/超时/无法获取连接，随后断言连接被归还、池仍可在上限内完成下一次查询，并保留前后 `size/num_idle`。

### B5：K13 证据包不完整且存在版本/文档不一致

- 冻结依据：K13 要求 README 命令真实可执行、版本/fixture/退出码完整、全 Requirement/Scenario 映射（`docs/engineering/p1-skeleton-acceptance-plan.md:85,138`）；证据包要求命令、退出码、关键原始输出（同文件 `:131-141`）。
- 版本不一致：
  - `source-manifest.json`（时间戳 21:20:41）仍把 25 个源文件中 13 个记成旧哈希（如 `electron/main.ts:9` 为 `B0545F73…`，当前实际为 `5C307184…`；`package.json:73` 为 `86CC22D8…`，当前为 `3F3C6FB0…`），并把 portable 长度记为 112,350,645、portable 哈希记为 `F039BE8C…`；最终 `REPORT.md:72`/`file-manifest.sha256:79-80` 记录的是长度 112,543,221、哈希 `F67DC66D…`。该文件未被 `REPORT.md` 标注为旧版本，仍在同一证据目录中。
  - `file-manifest.sha256:79` 的 unpacked exe 路径被写成 `syncwave-web/release/win-unpacked/??.exe`，不是实际文件名 `同频.exe`；我手工按实际文件核对，哈希 `f6405f3c…` 与报告一致，但标准清单校验器会报缺失。
  - `screenshots/desktop-1280-idle.png`、`desktop-1440-idle.png` 实际显示三张卡片“不可用”，不是“未检查”。原因在 `syncwave-web/tests/electron.e2e.mjs:67,69-73`：初始 1280 idle 截图之后，宽度循环会在 960 检查完成后再次写 `1280-idle`，在 1280 检查完成后再次写 `1440-idle`，旧状态被覆盖。`desktop-960-idle.png` 才是真正启动空态。功能状态转移仍由测试断言覆盖，但 idle 状态截图证据被错误标注。
- 缺失证据：
  - `REPORT.md` 没有给出 Requirement/Scenario 到 K 项的显式映射表（本报告第 4 节只作为独立验收补出的核查映射，不替实现者补原始自测证据）。
  - 证据目录中找不到 Web `pnpm build`、`pack:dir`、`pack:win` 的原始命令/退出码日志；`REPORT.md:30` 有通过声明，最终产物和打包态 E2E 可以间接支持构建结果，但 K01/K13 仍缺注册命令的原始输出。
  - `pnpm dev` 没有执行证据；`syncwave-web/README.md:20` 将其列为开发入口，但当前工作区 Electron 受 Low Mandatory Level 影响，既有自测记录（`syncwave-web/test-results/native-launch-investigation.md:5-14`）显示 workspace 启动失败。最终 E2E 使用的是 Temp 部署副本（见第 3 节），不是 `pnpm dev`。
  - Web 失败基线 `k02-web-failure-baseline.txt:15` 引用 `tests/negative-baseline.test.mjs`，该文件当前未保留；基线日志本身不能从仓库重新执行，不满足 K02“真实可执行入口”的可复现性要求。
- 文档与实现冲突：`syncwave-rust/README.md:43` 写“桌面解析应容忍未知新增 check 与空 checks”，但 `syncwave-web/README.md:34` 写 S1 严格校验依赖字段集合，`syncwave-web/electron/health-policy.mjs:40-42` 也严格拒绝未知字段及空 checks。二者必须统一为当前合同，不能让读者据此误认前向兼容已实现。
- 结论：即使行为测试多数通过，K13 版本证据包、映射、原始命令和回归入口仍未达到 `passed` 要求。

## 2. 实际执行过的独立核验

以下为本报告作者独立执行的检查；没有把实现者摘要当作最终结论。

| 检查 | 命令/方式 | 结果 |
|---|---|---|
| OpenSpec 严格校验 | `openspec validate p1-project-skeleton --strict` | 退出 0：`Change 'p1-project-skeleton' is valid`。OpenSpec CLI 1.13.1。 |
| 相对链接 | 对 AGENTS、两工程质量 README、`docs/engineering`（不含 evidence 原始日志）、`docs/refactor`、当前 change 文档做 Markdown 相对链接解析 | 23 个 Markdown 文件、157 个相对链接，0 个不可解析。 |
| Web 类型检查 | `pnpm --dir syncwave-web typecheck` | 退出 0。 |
| Web lint | `pnpm --dir syncwave-web lint` | 退出 0，`eslint . --max-warnings 0`。 |
| Web 单元/契约测试 | `pnpm --dir syncwave-web test` | 退出 0，9/9 通过（health-policy 6、security 3）。 |
| 清单哈希 | 解析 `file-manifest.sha256`，对工作区逐项 `Get-FileHash -Algorithm SHA256`；另手工核对实际 exe | 87 项中 86 项匹配；唯一失败项是 manifest 中 `win-unpacked/??.exe` 路径编码，实际 `同频.exe` 的 SHA-256 为 `f6405f3c…`，与报告一致。 |
| WSL Docker 当前状态 | `wsl -d Ubuntu-22.04 -- docker version/ps`；`docker compose ... config -q` | Server 29.8.1，Compose v5.5.1；项目 `syncwave-s1-20261215` 正在运行 3 个依赖 + 3 个应用容器；`config -q` 退出 0。未启停或修改任何容器。 |
| 当前真实健康入口 | 读取 `http://127.0.0.1:17001/17002/17003/health/live` 和 `/health/ready` | 6/6 返回 200；三个 ready 均为 `status:"ok"`，检查项为 identity PG/Redis、collaboration PG/NATS、realtime Redis/NATS。 |
| Git 只读核对 | 当前进程设置 `GIT_CONFIG_COUNT=0` 后执行 `git rev-parse HEAD`、`git status`、`git check-ignore`；未改仓库 git 配置 | HEAD `ea69b4ca…`；分支 `refactor`；`.env` 与 `*.local.env` 被忽略。 |
| 秘密扫描（非输出值） | 读取 `.env` 的 10 个值，仅对 evidence、Web `src/dist/dist-electron` 文本搜索并报告是否命中；搜索实现不打印值 | 仅开发端口字面量出现在报告/启动日志中；未发现 `.env` 密码值出现在上述范围。 |
| 关键证据算术 | 解析 `health-*.json`、`k05-*.json`、`k06-*-ready.json`、`k09-graceful.txt`、`k12-*` | K04 18 份，每份 `attempts=20,conforming=20`；K05 54 份，每份 10/10，且按三依赖/两轮/服务的 200/degraded/503 矩阵一致；K06 4 份可降级 ready 均 10/10；K09 9 行均为 `stop_rc=0`、`exited|0|false`、20 个在途响应；K12 61 个样本、12.25 分钟、全部 ready 200/ok，请求计数从 186→308 / 185→306 / 329→450。 |
| 产物哈希 | `Get-FileHash` 实际产物 | app.asar `4fddb889…`；unpacked exe `f6405f3c…`；portable `f67dc66d…`；与 `file-manifest.sha256` 和 `REPORT.md:72` 一致。 |
| 截图/临时部署核查 | 查看最终截图、`packaged-contract.json`、`%TEMP%` 下的最终部署副本与 portable 解包目录 | 最终部署副本 app.asar 哈希与最终产物一致；打包态合同 `packaged=true`、Electron 45.7.0、三尺寸 960/1280/1440、9 组对比度报告最低 5.291、consoleErrors=0。发现 B5 的 idle 截图标注问题；portable 现场见 B1。 |

**未独立重跑的部分**：本轮未重跑 Rust 编译/测试、真实依赖故障矩阵、10 分钟资源窗口、Electron E2E、`pack:dir`、`pack:win`、portable 启动，也未启动任何替代服务。原因是验收约束禁止修改源码和生成物、且要求保留环境；上述结论基于代码/文档/原始证据绑定和已执行的可只读检查。长测证据不能跨版本重用，本报告只在记录版本/窗口前提下审查其一致性，没有把它当作生产容量证明。

## 3. 已验证事实与未验证项

### 3.1 已核实（不能抵消第 1 节阻塞）

- Rust 代码实际只注册 `/health/live`、`/health/ready`、`/metrics`；没有业务路由、业务表、迁移、Outbox/Inbox、Router Worker（`syncwave-rust/crates/platform/src/server.rs:35-40`；`services/*/src/main.rs`）。`http_contract.rs:50-58` 断言未实现路由 404。
- Rust 依赖矩阵和配置隔离在代码中成立：Identity PG 必需/Redis 可降级，Collaboration PG 必需/NATS 可降级，Realtime Redis+NATS 必需且拒绝 PG（`health.rs:230-258`、`config.rs:80-145`）；runtime 启动还验证 `current_database/current_user`、非超级用户、不可建库/建角色（`health.rs:106-124`）。
- PG 池恢复使用 `test_before_acquire(true)`（`health.rs:71-79`），与 K05 两轮 PG 重启后 ready 恢复证据一致；未发现应用级重试、额外业务写入或隐式任务链。
- 源码服务启动/退出逻辑具备一次初始探测、必需失败安全退出、依赖关闭和 5 秒退出预算（`server.rs:97-137`）；K09 真实 `docker stop`/SIGTERM 的证据有效且退出码 0、无 OOM、约 465–680 ms。
- Web 安全设置符合合同：`nodeIntegration=false`、`contextIsolation=true`、`sandbox=true`、`webSecurity=true`；权限请求拒绝、导航/重定向/新窗口/webview 拦截、CSP 无 `unsafe-inline/unsafe-eval`、固定 Radix scroll-lock CSS hash（`syncwave-web/electron/main.ts:53-78`；`security.test.mjs`）。Preload 仅 5 个方法（`preload.ts:3-9`）；Main 验证主 frame/本窗口/参数长度/固定服务 ID（`main.ts:16-39`）。
- 健康 IPC 有 2 秒总 deadline、16 KiB 上限、无重定向/重试、同服务 busy 不排队（`health-policy.mjs:62-95`、`main.ts:29-39`）。Web 单元测试与最终打包态 E2E 的计数/拒绝测试与代码一致。
- UI 是三栏原创现代壳，真实空态、真实设置/服务状态，无假账号/会话/消息；基础控件为 shadcn 结构的 Button/Dialog/Input/Badge，使用 Radix 底层（`src/shared/ui/*.tsx`、`desktop-shell.tsx`）。最终 `packaged-contract.json` 证明 `packaged=true`、三尺寸交互、焦点/对比度/无控制台错误等合同测试。
- 最终打包态 E2E 的时间/哈希绑定是可复核的：`%TEMP%\syncwave-desktop-release-b365b75805d541a882461c1bc7858dfd\win-unpacked\resources\app.asar` 的哈希为 `4fddb889…`，与最终产物一致，目录创建于 22:23:16；`test-results/packaged-contract.json` 与截图时间在 22:24；这支持“最终打包态 E2E 使用的是最终 app.asar”。原始命令/环境变量未单独记录。
- 最终产物、截图、原始 JSON 未被 secret 值污染；`.env`/`*.local.env` 被 gitignore，源码清单未纳入秘密文件。

### 3.2 未验证或仅部分验证

- K14 portable 离线启动：**未验证**（B1）。K14 unpacked 启动/窗口/安全/真实后端已由最终打包态证据覆盖。
- `pnpm dev`：**未验证**；既有 workspace Electron Low Mandatory Level 记录显示该路径在本机失败，最终测试使用 Temp 部署副本。K14 计划命令清单没有 `pnpm dev`，但它仍在 README 的开发入口中。
- Dockerfile 构建/部署：**未执行**。S1 的冻结 spec/K01–K14 没有把镜像构建或部署列为必需门禁，生产部署也明确排除；因此不把“未构建 Dockerfile”单独作为 S1 `failed` 理由。但 README 中的 `docker build/run` 命令属于未验证的扩展入口，不能写成已验证；若把“README 全部命令”作为 K13 验收范围，应补跑 Dockerfile 或明确标注为可选/后续。
- 真实后端 Electron E2E 只验证了三个服务 `ok` 状态（`real-backend-electron-final.txt`），没有在 Electron 内通过真实 Rust 503/degraded/不可达链路复验；这些状态由受控 HTTP fixture 和 Rust 侧故障证据分别覆盖。计划允许 fixture 与真实后端分开，但如需“真实后端五状态”必须另加。
- `390px` renderer 开发视口：没有证据。合同只要求其作为 renderer 开发检查，不作为原生窗口承诺；本报告不把它列为 S1 阻塞，但也不能声称已验收。
- 长测的当前版本绑定只通过最终源文件哈希、报告、容器当前状态和观察窗口间接确认；证据中没有记录应用容器二进制哈希或镜像不可变 ID。重跑时应补充。

### 3.3 环境限制

- Windows 11 10.0.26300；WSL Ubuntu-22.04；Docker 29.8.1；Compose v5.5.1；Node v24.24.0；pnpm 10.10.0；Rust 1.93.0（固定镜像）；Electron 45.7.0。
- 工作区 `syncwave-web/node_modules` 的 Electron 被 Low Mandatory Level 标记触发原生 Chromium CHECK；最终测试改用普通用户 Temp 部署副本。该副本 asar 哈希与最终产物一致，可作为本机部署差异下“打包态 E2E”的证据，但不修复、也不等于验证了 `pnpm dev` 或 workspace 原生启动。
- 当前 WSL Docker 项目仍在运行，但本报告没有把这些当前容器当作历史 K04–K12 证据的延长窗口；历史窗口以各自 JSON/日志时间为准。

## 4. Requirement/Scenario 与 K 项覆盖

### 4.1 Spec Requirement/Scenario

| Requirement/Scenario | 核查结果 |
|---|---|
| 工程骨架可重现构建/验证（Scenario 新环境重现） | 部分：当前 Web typecheck/lint/test 独立通过；Rust 有最终测试原始日志；但 K01 原始 fmt/build 输出、Web build/pack 原始日志和 K13 映射缺失，`pnpm dev` 未验证。 |
| 工具或真实依赖不可用如实 blocked（Scenario 2） | 已识别 WSL/Docker/真实依赖可用；未用 mock 替代真实依赖。 |
| 健康 live/ready 区分（正常一次） | K04 18 份 20/20、K06 可选 ready 10/10、当前真实 health 200/ok；代码 live 不探测、ready 每依赖一次。 |
| 运行中依赖失联及恢复 | K05 54 份、三依赖/两轮矩阵和 live 200/ready 503 均复核通过。 |
| 配置/隔离/秘密（缺配置与错凭据） | K03 三种错误、runtime 角色/越库/管理员拒绝、K06 可选错误已复核；K06 必需 NATS 和 fixture 最低数缺口见 B3。 |
| 服务角色越库被拒绝 | K07 的 metadata/跨库/管理员拒绝真实测试通过；K07 错误/取消归还缺口见 B4。 |
| 本地依赖/夹具（基础功能） | K08 Redis/Core/JetStream 20 次、file-backed durable、两轮重启恢复；测试 cleanup 只删自身随机资源。 |
| 测试夹具不污染遗留环境 | Docker project、卷、subject/key/stream 命名隔离；本轮未停止他人容器；证据审查未发现越界清理。 |
| 服务生命周期（在途请求与退出） | K09 3 轮 × 3 服务真实 SIGTERM、在途 20 请求、退出 0、无 OOM，通过。 |
| 连续运行与资源回落 | 10 分钟窗口有 61 样本且资源稳定，但 1/5/10 工作者档/故障取消未在窗口内覆盖（B2）。 |
| Electron 公共壳真实状态/无假业务 | 三栏、真实空态、健康状态、无假数据；最终打包态 E2E 与截图支持；idle 截图标注问题见 B5。 |
| 用户检查服务状态/两视口键盘 | 最终打包态 E2E 交互和 9 组对比度、焦点、窗口控制、reduced motion 通过；真实后端只覆盖 ok（3.2）。 |
| 桌面 IPC/页面权限 | 主 frame、窗口动作、非法 ID/URL/导航/新窗口/权限拒绝均有测试；Node 不可见和 CSP 已复核。 |
| Windows 桌面打包与离线壳启动 | **未通过**：unpacked 通过，portable 无有效窗口证据，且 tasks 4.4 未完成（B1）。 |
| 阶段范围/独立证据真实 | 无业务 API/Worker/空表/假页面；但 K13 映射、原始命令、版本证据不一致，且独立验收获 `blocked`（B5/B1）。 |
| 后续业务尚未进入范围 | 未发现注册/房间/消息/同步等业务路由或假页面；未实现路由 404。 |

### 4.2 K 项覆盖

| K 项 | 核查结论 |
|---|---|
| K01 构建/静态边界 | 部分：Web 当前 typecheck/lint/test 通过；Rust 原始日志覆盖 build/clippy/test；fmt 输出、Web build/pack 原始命令/退出码未在证据包完整呈现。 |
| K02 注册/失败基线 | 部分：Rust 失败基线脚本及日志存在；Web 失败基线日志真实但引用的临时测试文件/脚本未保留，不能从当前仓库重跑。 |
| K03 配置错误/脱敏 | 通过（3 个真实进程失败样例与安全 code；无秘密输出）。 |
| K04 正常 live/ready | 通过（18 份、20/20、1/5/10 档）。 |
| K05 依赖失联/恢复 | 通过（54 份、10/10、两轮、矩阵一致）。 |
| K06 错凭据/超时/noRetry | 未满足：必需 NATS 负向启动缺失，PG/NATS fixture 数不足 3，真实 PG/NATS 探测次数证据不足（B3）。 |
| K07 PG 角色/资源 | 部分：metadata/跨库/管理员拒绝、池上限 1/5/10 通过；取消/错误后连接归还缺证据（B4）。 |
| K08 Redis/Core/JetStream | 通过（4 项真实集成测试、20 次/PING/TTL/Core/JS、两轮 JetStream 重启、只清自身资源）。 |
| K09 启停/优雅退出 | 通过（3 轮 × 3 服务真实信号、在途响应、退出 0、无 OOM）。 |
| K10 桌面状态/无假业务 | 打包态 E2E 覆盖三尺寸/状态/合法拒绝、无 fake；真实后端仅 ok 状态，原始 real-backend 文件未记录可执行文件路径。 |
| K11 可访问性/窗口 | 通过主要行为：焦点、对比度、窗口控制、键盘、reduced motion、无整页溢出；但 1280/1440 idle 截图为错误状态（B5）。 |
| K12 持续运行/资源回落 | 未满足：10 分钟窗口无 1/5/10 持续工作者及窗口内故障/取消（B2）。 |
| K13 文档/独立验收 | 未满足：缺少 Requirement/Scenario 映射、部分原始命令日志、临时基线未保留；`source-manifest.json` 与最终版本冲突；README/解析器合同冲突（B5）。 |
| K14 Windows 打包/离线启动 | **阻塞**：unpacked 构建/打包态启动通过；portable 的窗口/应用启动证据无效，tasks 4.4 未完成（B1）。 |

## 5. 被测版本与文件哈希

### 5.1 版本

- 分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；工作区存在未跟踪的 `syncwave-rust/`、`syncwave-web/`、文档/OpenSpec 等，根 `.gitignore` 有修改。被测最终清单是 `file-manifest.sha256`（证据目录内），不是只有 HEAD。
- `file-manifest.sha256` 包含 87 项（源码、文档、配置、锁文件和最终打包产物），其中 `release`/生成物只以最终 `app.asar`、unpacked exe、portable exe 形式纳入；`node_modules`、`target` 和开发 `.env` 不在源码清单内。
- 清单与当前源文件逐项核对通过（除 B5 的路径编码项）；`source-manifest.json` 的 13/25 源哈希与产物版本已过期，不能作为最终绑定证据。

### 5.2 关键当前文件哈希（SHA-256）

| 文件 | 当前哈希（前 8 位） |
|---|---|
| `syncwave-web/electron/main.ts` | `5c307184` |
| `syncwave-web/electron/preload.ts` | `d268fb42` |
| `syncwave-web/electron/health-policy.mjs` | `3bbe2e51` |
| `syncwave-web/src/app/desktop-shell.tsx` | `c71f421a` |
| `syncwave-web/src/styles.css` | `f9f71153` |
| `syncwave-web/package.json` | `3f3c6fb0` |
| `syncwave-web/tests/electron.e2e.mjs` | `54baafde` |
| `syncwave-rust/crates/platform/src/health.rs` | `2597ba7c` |
| `syncwave-rust/crates/platform/src/server.rs` | `f9fe6993` |
| `syncwave-rust/crates/platform/src/config.rs` | `f7d377c4` |

### 5.3 最终产物

| 产物 | 大小 | 哈希（SHA-256） |
|---|---:|---|
| `syncwave-web/release/win-unpacked/resources/app.asar` | 45,065,325 B | `4fddb8898b484d4f890c11dcf57f1096b1724334a5a6b1034090e961558d4443` |
| `syncwave-web/release/win-unpacked/同频.exe` | 250,777,088 B | `f6405f3cda814badb68d3e305e0790eb006c0c9564749fd8fde1d852464451cf` |
| `syncwave-web/release/Syncwave-0.1.0-win-x64-preview.exe` | 112,543,221 B | `f67dc66d05411d4df2d70eaefa2e984afabd5becd0a7cb9bc209fe563d95b4a2` |

`source-manifest.json` 仍记录 portable 112,350,645 B / `F039BE8C…` 和 asar `8C66C6F8…`，与上述最终产物不一致；这是 B5 的版本证据缺陷，不是最终产物哈希冲突（最终三份哈希与 `file-manifest`、`REPORT.md:72` 一致）。

## 6. 最终结论与授权边界

- **S1 结论：`blocked`。**
- 必然阻塞：K14 portable 必需门禁无有效通过证据且 tasks 4.4 未完成（B1）；K12 10 分钟窗口未覆盖 1/5/10 工作者/窗口内故障取消（B2）；K06 冻结最低 fixture/必需 NATS 负向证据不足（B3）；K07 取消/错误连接归还断言缺失（B4）；K13 版本证据、原始命令、映射和回归入口不完整（B5）。
- 已通过或可复核项（OpenSpec 严格校验、相对链接、当前真实依赖 health、Web 单元/契约测试、K03/K04/K05/K08/K09 等）**不能抵消**上述必需门禁。
- 未发现足以直接判为 `failed` 的已证实生产安全/数据不变量失败，但这不等于通过；portable 问题若按 B1 重跑仍无窗口，应按 K14 行为不符升级为 `failed`。验收规则要求 `failed/blocked` 分别保留，当前最终判定只取 `blocked`。
- **本报告不授权**后续 S2–S7 Apply、提交、合并、推送、发布、归档、停止服务、清理卷或切换分支。后续必须先清除上述必需阻塞，绑定新证据，再由新的独立验收者复核。
