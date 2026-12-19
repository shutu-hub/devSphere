# im-conversation-pin Web/Electron Apply 证据

日期：2026-12-17（Asia/Shanghai）；owner：impl-web；分支/基线：`refactor` @ `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交）；状态：**自测完成；真实 pin E2E 与受影响 G2 回归通过；独立验收尚未执行**。本报告只覆盖 Web/Electron；pin 后端证据（迁移 0005、API、SQL EXPLAIN、后端测试）在 `../../20261217-apply/REPORT.md`（impl-collaboration）。未改后端/OpenSpec/tasks/产品文档，未提交/推送/归档，未改 restart policy 或 env。

## 1. 结论

- 最终真实打包 Electron：
  - **pin E2E `tests/chat-pin.e2e.mjs`：3/3 pass，exit 0**（`pin-e2e-run.log`；14:31:22–14:32:03）。
  - **受影响 G2 回归：23/23 G2 文件最终通过**：首次顺序运行 + 续跑中 21 个 G2 文件 exit 0；`electron.e2e` 首次 full-suite 出现一次瞬时对比度采样失败，单独重跑及额外 3 次连续重跑全部 pass（共 4 次，2/2）；`auth.e2e` 在 Identity 重建窗口后执行 exit 0（2/2）。无剩余 skipped G2 文件。
  - `chat-pin` 也包含在 24 文件顺序运行中并 exit 0（`g2-regression/final-chat-pin.e2e.log`）。
- 所有真实运行均使用真实打包 Electron + 真实 Identity/Collaboration/Realtime B/PostgreSQL/Redis/NATS；未使用 mock/浏览器替代；无字段校验放宽。
- 每个文件执行前检查 17001–17004 health 200；最终状态 17001–17004 health 200（`final-health.txt`）。
- 真实 pin 后端迁移 0005 已应用；pin API 顶层响应契约 `{room_id, membership_epoch, pinned, preferences_version}` 与 summary/detail/sync membership pin 字段均按 Lead 冻结契约验证通过。
- 仍未完成：最终独立验收；pin 后端性能 P99/干净窗口 EXPLAIN 复测（由后端/最终集成补，见后端报告 §6）。未提交/推送/归档。

## 2. Revision、包与指纹

- HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`，branch `refactor`。
- 源文件指纹：`source_files=123`，`tree_sha256=1B80FAF2979492A0FA994CFA1D74E1ECD965A8D1DC46BDFBE37A75A161FE642C`（`source-file-hashes.txt` / `revision.txt`）。
- 打包：`pnpm --dir syncwave-web build` + `electron-builder --win --x64 --dir --config.electronDist=<官方缓存 electron-v45.7.0-win32-x64.zip>`；最终包构建于 14:18:21（产品代码此后未改，后续只有测试/证据变更）。
- 最终包：`%TEMP%\syncwave-packaged-test\同频.exe`；exe SHA-256 `9A68E4E2142BAE571B739D95D1D9BC9A0CD2283F6216CAABED3B88E7F1776245`；app.asar SHA-256 `014FE9F440C1BE8B8D2285B2C576685D183D26182CA88869E82930A35B2BFA98`（`package-info.txt`）。
- 包绑定：从 app.asar 提取 `dist/index.html`、`dist/assets/index-DN-NXETs.js`、`dist/assets/index-CsPMIQsI.css` 与当前最终 build 逐字节相等（`package-binding.txt`；651051B JS / 48925B CSS / 713B HTML）。
- Electron 45.7.0 / Chromium 156.0.8078.129 / Node v24.24.0 / pnpm 10.10.0；Windows NT 10.0.26300.0。
- 安全边界保持：sandbox、contextIsolation、nodeIntegration=false、webSecurity、既有 CSP、Preload/Main token 边界均未放宽；包运行在普通 ACL 临时路径，不使用 `--no-sandbox`。

## 3. 实现（Web/Electron，仅 `syncwave-web/**`）

- 类型/严格校验：`MembershipView` 强制 `pinned:boolean`、`preferences_version:positive safe int`，缺字段/错误类型直接 `invalid_response`；`RoomPinView` 顶层严格校验 `{room_id, membership_epoch, pinned, preferences_version}`（`membership_epoch` 按既有安全整数规则）；`setRoomPin` 调用 `PUT /v1/rooms/{id}/pin` body `{pinned}`。
- 合并/排序：`mergeRoomSummary` 独立 `preferences_version` 守卫、新 epoch 重置、`acl_version`/`profile_version` 独立；`applyPinToRoomSummary` 同 epoch/非旧版本才接受；`sortRoomDirectory` 完整目录按 `pinned DESC, last_activity_at DESC, id DESC`，目录未完整时保留活动顺序；`directoryComplete` 由真实 sync rooms 段/重建完成驱动。
- 运行时：真实 PUT 响应版本守卫后更新 Query，并等待提交后完整 rooms 同步收敛；失败保留权威状态、真实 pending/错误/重试/刷新；无本地假成功、无自动重发；房间移除清 pin UI 状态。
- UI：会话行独立官方 DropdownMenu，真实“置顶会话/取消置顶”；当前状态在可访问名称与图标 sr-only 文本中表达；未读/摘要/时间/选中/草稿保持；pending `role=status` + 禁用重复项；失败 `role=alert` + 重试/刷新；44px、键盘、Escape/焦点归还、行重排/移除回退、reduced-motion；无 DND/通知/置顶消息入口。
- Main：精确 `PUT /v1/rooms/{id}/pin` + `{pinned:boolean}` 白名单/校验；未改 Preload/CSP/sandbox；无新依赖或 IPC 通道。
- 测试实现：更新严格夹具/校验/策略测试与真实 E2E helper；新增 `tests/chat-pin.e2e.mjs` 三个场景和 `test:e2e:pin` 脚本；`tests/chat-realtime-proxy.mjs` 仅增加真实同步响应延迟，不生成假响应。

## 4. 命令、退出码与日志

### 4.1 静态/单测/构建

| 命令 | 结果 | 日志 |
|---|---|---|
| `pnpm.cmd typecheck` | exit 0 | `typecheck.log` |
| `pnpm.cmd lint` | exit 0 | `lint.log` |
| `pnpm.cmd test` | exit 0，**71/71 pass**（G2 68 + pin 3） | `unit-tests.log` |
| `pnpm.cmd build` | exit 0 | `build.log` |
| `node --check tests/chat-pin.e2e.mjs` / `tests/chat-realtime-proxy.mjs` | exit 0 / 0 | `static-results.txt` |

### 4.2 Pin E2E

- 命令（`syncwave-web`）：`$env:SYNCWAVE_TEST_EXECUTABLE = Join-Path $env:TEMP 'syncwave-packaged-test\同频.exe'; node --test tests/chat-pin.e2e.mjs`。
- 最终结果：**3/3 pass exit 0**，`pin-e2e-run.log`。
- 覆盖：
  1. 真实 `置顶/取消置顶`、目录排序；草稿/选中/未读保持；API 对比 `last_seq/last_change_seq/last_activity_at/last_message/epoch/last_read_seq/has_unread/acl_version` 无副作用；no-op 目标值不递增版本；同账号第二 Electron profile reload 后跨设备收敛；群成员被移除再邀请的新 epoch 重置 `false/1`；键盘打开菜单/Escape/焦点归还、菜单/行对比度、菜单项/触发按钮 44px、390/960/1280/1440 无横向溢出（截图 `pin-menu.png`、`pin-pinned.png`、`pin-390.png`）。
  2. 成员被移除后在旧目录上置顶：真实 API 失败，显示“你已不在该会话中”`role=alert`，保留旧行与重试/刷新，点刷新后行被真实移除（`pin-error.png`）。
  3. 真实代理延迟 pin 前已到达的 `/v1/sync` 响应：pin 响应合并且 pending 时验证 `pending spinner` 在 reduced-motion 下 `animationDuration=0s`；释放旧同步后新置顶不被旧摘要覆盖，pending 收敛，最终 API 真实 `pinned=true`/版本递增。
- 历史尝试：首次 pin 运行 2/3 通过，1 项失败为菜单打开动画中对比度采样（`text` 过渡 opacity 0.11）；这是测试时序，增加 350ms 稳定等待后重跑 3/3；首次失败日志被最终日志覆盖（无产品修改）。

### 4.3 受影响 G2 真实回归

- 24 文件顺序列表（23 G2 + `chat-pin`），每文件前等 health：先跑 18 文件（含 electron 首次失败、chat-pin、a11y 等）；14:26 因 Identity 环境约束在 `auth.e2e` 前停止，续跑 5 个非 Identity 文件；Identity 重建后补跑 `auth.e2e`。结果与原始日志见 `g2-regression/g2-regression-results.txt` 与 `g2-regression/final-*.log`。
- **最终：G2 23/23 通过（含 electron 单独重试与 auth 重建窗口）；pin 3/3；无跳过项。**
- 单文件失败/重试：
  - `tests/electron.e2e.mjs` 首次 full-suite：exit 1，960px 状态下 `不可用` Badge 对比度采样为 1.0（fg/bg 同为 destructive 色），日志 `electron-attempt1-fail.log`、截图 `artifacts/electron-960-unavailable-attempt1.png`。没有产品代码变更；单独重跑 `electron-retry.log` 及额外 3 次连续重跑 `electron-repeat2..4.log` 均 2/2 pass。最终状态 PASS；保留首次失败供独立验收复核（疑似动画采样/偶发时序，未改该既有测试）。
  - `tests/auth.e2e.mjs`：首次按 lead 要求在 Identity 重建前跳过（Identity 源码已更新但旧容器 env 缺 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`，不能 stop/restart）；lead 重建 Identity 并确认健康后运行，exit 0，2/2 pass（`g2-regression/final-auth.e2e.log`）。
- 服务故障注入：`chat-pending` stop/start Collaboration，`chat-reconnect` stop/start Realtime B，`auth.e2e` stop/start Identity（均在 finally 恢复/由测试收尾）；最终 17001–17004 全 200（`final-health.txt`）。测试未操作其他项目资源，未改 restart policy/env。
- G2 strict 字段回归关键：所有真实 sync/room 测试在 pin 字段存在下通过，无字段放宽；既有联系人/群/断言无失败。

## 5. 环境事件与协调记录

- **06:15:21Z**：WSL/Docker 环境重启，9 个 `syncwave-s1-*` 容器 Exited(255)，17001–17004 不可达；impl-collaboration 确认非其停止。
- **06:17:41Z**：Docker 守护进程再次重启（dockerd 启动 06:17:51Z），syncwave 容器优雅 exit(0)；其他项目容器有 restart policy 自动启动。
- **06:19:35Z**：lead 启动 9 个项目自有容器；06:19:41Z 17001–17004 health 200。impl-web 未修改 restart policy/env。
- **14:25Z 附近**：Identity 源码重建并新增必需 env token；旧 Identity 容器（06:19:37Z）保持运行；impl-web 按 lead 指示在 `auth.e2e` 前停止，完成其他文件；lead 重建 Identity 后 `auth.e2e` 运行通过。
- 本次 Web pin E2E/回归未操作 Identity（除测试自身 auth.e2e 在授权窗口内 stop/start）；`chat-pending`/`chat-reconnect` 的 Collaboration/Realtime B 重建后恢复健康。
- 首次 pin E2E 与 electron fixture 的失败/重试见 §4.2/§4.3；无其他服务稳定性或跨测试干扰导致最终失败。

## 6. 证据索引

目录：`docs/engineering/evidence/wechat-im-parity/pin/web/20261217-apply/`

- `REPORT.md`（本文件）；`revision.txt`；`source-file-hashes.txt`；`environment.txt`；`package-info.txt`；`package-binding.txt`；`final-health.txt`
- `pin-e2e-run.log`；`g2-regression-summary.txt`
- `g2-regression/g2-regression-results.txt`；`g2-regression/final-*.log`；`g2-regression/final-auth.e2e.log`
- `electron-attempt1-fail.log`；`electron-retry.log`；`electron-repeat2.log`..`electron-repeat4.log`
- `typecheck.log`、`lint.log`、`unit-tests.log`、`build.log`、`static-results.txt`
- `artifacts/`：`pin-menu.png`、`pin-pinned.png`、`pin-390.png`、`pin-error.png`、`electron-960-unavailable-attempt1.png`，以及已复制的 G2 关键截图（`g2-group-sheet.png`、`g2-group-sheet-390.png`、`g2-direct-sheet.png`、`g2-contacts-1280.png`、`contacts-*.png`、`chat-ui.png`）
- 前置 blocked 证据：`../../20261217-web-blocked/REPORT.md`（pin 后端实现前）
- 后端证据：`../../20261217-apply/REPORT.md`（impl-collaboration）

## 7. 剩余项

- 独立验收尚未执行；结论必须由未参与实现的新独立 Agent 复核。
- `electron.e2e` 首次失败但 4 次单独重跑通过，存在低概率时序/渲染偶发风险；已保留原始失败证据，未修改该测试；最终验收建议重跑确认。
- pin 后端性能采样（1/5/10×≥1000 P99）与干净窗口 EXPLAIN 复测仍按后端报告未完成，不属于 Web 自测通过项；不得将当前证据宣称为 pin 性能验收。
- 首次 pin E2E 的时序失败日志未保留（被最终日志覆盖），最终 3/3 日志完整；已在此说明。
- 无其他 G2/pin 实跑跳过项；未提交/推送/归档/部署。
