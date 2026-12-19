# G2 Web/Electron Evidence Index

目录：`docs/engineering/evidence/wechat-im-parity/g2/web/20261217-apply/`

最终结论自测：23/23 Electron E2E 文件 exit 0；静态检查/单测/构建 exit 0。**最终以 `final-*.log` 与 `e2e-final-suite-results.txt` 为准**；前缀 `e2e-*.log` 的较早批次日志是重试历史（原因见 `REPORT.md` §4.3），不作为最终结论。

## 基础绑定信息

- `REPORT.md`：实现与自测总报告
- `revision.txt`：branch/HEAD/worktree status、源文件数、tree SHA-256
- `source-file-hashes.txt`：122 个受审源文件（src/electron/tests/package/lock/index/vite/tsconfig/components/eslint）SHA-256
- `environment.txt`：OS/Node/pnpm/Electron/Chromium、打包路径与 exe/asar SHA-256、最终服务健康与容器状态、迁移/FK 状态、CSP/sandbox 摘要
- `packaged-exe-sha256.txt`：最终打包 exe SHA-256

## 静态/构建

- `static-results-final.txt`：typecheck=0、lint=0、test=0、build=0、pack-dir=0
- `typecheck.log`、`lint.log`、`unit-tests.log`（68/68）、`build.log`、`pack-dir.log`
- `static-results.txt`：早期嵌套命令汇总（lint 曾因临时 debug 脚本失败，已删除并复跑；以 final 为准）

## 最终真实 Electron E2E（23 文件，均 exit 0）

- `e2e-final-suite-results.txt`：每个文件 exit code 与耗时 + `FINAL_SUITE_DONE`
- `final-electron.e2e.log`（受控 HTTP fixture 桌面壳安全/CSP 回归）
- `final-real-backend.e2e.log`（真实 Rust 健康）
- `final-chat.e2e.log`
- `final-chat-contacts.e2e.log`（G2 联系人/申请/备注/解除/拉黑隐私）
- `final-chat-groups.e2e.log`（G2 群创建/资料/邀请/角色/禁言/全禁/转让/退出/解散）
- `final-chat-sync-limit.e2e.log`（G2 真实 BFF 2MiB 最坏页 502→同 cursor 50→25 有界回退，已脱敏）
- `final-chat-g2-a11y.e2e.log`（新 Surface 对比度/44px/390px/焦点归还/桌面尺寸）
- `final-chat-two-node.e2e.log`
- `final-chat-member-conflict.e2e.log`
- `final-chat-history.e2e.log`
- `final-chat-layout.e2e.log`
- `final-chat-auth-refresh.e2e.log`
- `final-chat-realtime-idempotent.e2e.log`
- `final-chat-account-switch.e2e.log`
- `final-chat-request-cancel.e2e.log`
- `final-chat-recovery-buffer.e2e.log`
- `final-chat-stale-state.e2e.log`
- `final-chat-two-room-recovery.e2e.log`
- `final-chat-sync-reset.e2e.log`
- `final-chat-sync-recovery.e2e.log`
- `final-chat-pending.e2e.log`
- `final-chat-reconnect.e2e.log`
- `final-auth.e2e.log`

## 早期重试历史日志（非最终结论）

- `e2e-g2-core.log`、`e2e-layout-account-switch.log`、`e2e-two-node.log`、`e2e-sync-recovery.log`、`e2e-reconnect.log`、`e2e-pending.log`、`e2e-recovery-buffer-stale.log`、`e2e-auth-refresh.log`、`e2e-auth-only.log`、`e2e-auth.log`、`e2e-two-node-auth-refresh.log`、`e2e-history-sync.log`、`e2e-shell-regression.log`、`e2e-results.txt`
- 失败与重试原因（Identity 容器重启竞争、sync-recovery 瞬态 page closed、two-node 旧 strict-mode 选择器、a11y 44px/动画采样）见 `REPORT.md` §4.3；最终全量套件已重新通过。

## 产物/截图（`artifacts/`）

- `packaged-contract.json`：受控 fixture 的 Electron 壳安全/CSP/preload/对比度/窗口契约结果
- `contacts-1280.png`、`contacts-390.png`、`g2-contacts-960.png`、`g2-contacts-1280.png`、`g2-contacts-1440.png`
- `g2-contact-profile.png`、`g2-new-friends.png`、`g2-add-friend.png`、`g2-blocks.png`
- `g2-group-sheet.png`、`g2-group-sheet-390.png`、`g2-direct-sheet.png`
- `chat-ui.png`、`chat-390-list.png`、`chat-390-chat.png`、`chat-960.png`、`chat-1280.png`、`chat-1440.png`

## 秘密扫描

已对证据目录文本日志与 artifacts 扫描 v3 opaque 凭据、JWT、常见凭据字段、数据库口令与 Bearer 凭据模式：未发现 token/密码/DSN。`final-chat-sync-limit.e2e.log` 仅记录 `status/limit/has_cursor/same_cursor`，不记录 opaque cursor 原值。
