# Phase 0 环境注记：Windows Electron 与工作区 ACL

日期：2026-12-16；性质：环境诊断；不改产品安全配置。

## 观察

- 主机：Windows 10.0.26300.0（Windows 11 26H2 系列）；工作区位于 `C:\Project\开发项目\devSphere`。
- 工作区/`syncwave-web`/`node_modules/electron/dist` 的 ACL 含特殊 AppContainer 风格 SID 与 `Mandatory Label\Low Mandatory Level`；没有 `ALL APPLICATION PACKAGES` 条目。
- 直接从工作区运行 `node_modules/electron/dist/electron.exe --version`（或 Playwright 以工作区路径启动 Electron）以 `-2147483645 (0x80000003)` 退出；`--disable-gpu` 无效，`--no-sandbox` 可退出 0。给 Electron dist 临时加 `ALL APPLICATION PACKAGES RX` 也不足以修复；未改产品代码/安全设置，该临时 ACE 已撤回。
- 把 Electron dist 或 `release/win-unpacked` 复制到具有普通 Windows ACL 的临时目录（`%TEMP%`）后，`electron.exe --version` 正常、真实打包 Electron 能启动。说明是工作区 ACL/宿主策略与本机 Electron sandbox 的组合限制，不是本产品启动逻辑或 ID 代码缺陷。

## 可复现的真实 Electron 运行方式

```powershell
pnpm --dir syncwave-web pack:dir
$dst = Join-Path $env:TEMP 'syncwave-packaged-test'
Remove-Item -Recurse -Force $dst -ErrorAction SilentlyContinue
Copy-Item (Resolve-Path 'syncwave-web\release\win-unpacked') -Destination $dst -Recurse -Force
$env:SYNCWAVE_TEST_EXECUTABLE = Join-Path $dst '同频.exe'
pnpm --dir syncwave-web test:e2e
```

命令在该环境实测 `test:e2e` 2/2 通过（2026-12-16，构建自当前工作树；详见该次执行输出）；同一打包路径下 `node --test tests/chat.e2e.mjs`（真实 Identity/Collaboration/Realtime 后端 + Electron）1/1 通过。旧 `release/win-unpacked` 的旧构建运行同一测试时会在新的 Web 断言处失败，因此每次应重建/复制当前包，不能沿用旧包。

`SYNCWAVE_ELECTRON_BINARY` 直连未打包 Electron 的测试入口把 `args` 设为空，不加载本项目主进程；真实 Electron 测试应使用上述已打包 `SYNCWAVE_TEST_EXECUTABLE` 路径。不得通过 `--no-sandbox` 降级产品安全设置来“通过”验证；本项目真实 Electron 验证采用普通 ACL 的临时安装路径保持 Chromium sandbox。

## 对计划的影响

- 旧 ID 基线报告中的“Electron 主机级无法启动”有可复现的工作区 ACL 绕行方式：用普通 ACL 的临时打包安装路径运行真实 Electron，仍保留 sandbox/webPreferences 验证。后续完整 Electron/聊天 E2E 可按此法在需要时运行。
- 这属于测试环境/宿主限制，不进入产品代码；不将 Electron 启动失败归因于功能实现。若迁移到普通 Windows 用户路径，同样应验证普通 ACL 与 Electron 版本兼容性。
- 后续 E2E 应保留实际启动的打包路径、构建版本、测试命令、退出码与结果；不能以浏览器模拟替代 Electron。
