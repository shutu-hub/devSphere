# Rust 底座 Windows 原生构建预检

2026-12-20（Asia/Shanghai）。PowerShell、Rust 1.93.0 `x86_64-pc-windows-gnu`。沿用已记录的两个候选提交、锁文件和加密特性。候选构建使用单独的 Cargo 缓存，避免锁住同频验收构建。 [固定候选](../20261219-candidate-intake/REPORT.md) · 各轮退出状态

| 候选 | 原生预检结果 |
| --- | --- |
| `str0m` | 到达 `aws-lc-sys 0.46.0` 的 C 编译。`cargo tree` 显示 `dimpl` 和 `rcgen` 的加密依赖仍引入 AWS-LC。直接用同一 GCC 编译 AWS-LC 的 C11 探针成功。Cargo 内的 CC 构建和 CMake/Ninja 编译器自检均失败，两个构建入口还未得到原生产物。 CC 构建 · CMake 构建 |
| `webrtc-rs/rtc` | 从固定提交创建隔离构建副本并复用已记录的锁文件。Cargo 取 `interceptor` 的 crates.io 索引时发生超时。单独 HTTPS 查询返回 200，失败保留为该次 Cargo 运行的依赖获取问题。 构建日志 |

两者仍待用统一夹具验证实际 Chromium 的 UDP、TURN/TLS、解码与反馈。原生构建预检用于定位环境问题。既有 Linux 上游库测试、Go 参考浏览器测试和预检结果分开保留。

## Windows 原生编译进展

独立最小 Rust build script 调用同一 `gcc.exe`。GCC 版本命令成功，实际子编译器在 Cargo 继承的 DLL 路径下静默退出 1；直接 PowerShell 调用同一 AWS-LC C11 文件成功。只将 UCRT 目录置于 C 编译器子进程 PATH 首位后，同一文件在 Cargo 子进程返回 0。使用该环境修正，固定提交的 `str0m` 原生库离线编译成功，包含 AWS-LC、`dimpl`、`str0m-rust-crypto`。 子进程对比 · 路径对照 · 实际库构建

同一原生二进制的 1,004 个 `str0m` 单元用例，在 `--no-default-features --features rust-crypto` 配置下通过 1,001 个。3 个 SCTP 测试报 `sctp-proto: no random fill installed`。其中一个裸配置用例单独执行再次复现。准备使用上游默认启用的显式 `sctp-rand` 功能复验，以保留真实 SCTP 随机源。 原生单元日志 · 单例复现

使用仓库内可重现的 [UCRT 编译器代理](../../../../../syncwave-rust/tests/fixture/rtc-r0/ucrt-compiler-shim.rs)，以 `--no-default-features --features rust-crypto,sctp-rand` 复验固定 `str0m` 提交，**1,004 / 1,004** 个 Windows 原生库测试通过。启用的是上游现有 SCTP 随机源特性。原始无随机源的失败记录保留。 原生环境 · 完整结果

`webrtc-rs/rtc` 的锁定依赖已以 Windows GNU 目标完整取得。用同一 Rust 工具链在隔离副本离线运行 `cargo test --offline --locked -p rtc --lib`，默认 `crypto-ring` 下 **343 / 343** 个原生库测试通过。两次运行使用各自固定源码及锁文件。 锁定获取 · 原生执行

复现时分别以 `gcc.exe` 和 `g++.exe` 命名编译器代理，设置 `SYNCWAVE_R0_UCRT_BIN` 指向真实 UCRT 工具目录及 `CC_x86_64_pc_windows_gnu`、`CXX_x86_64_pc_windows_gnu` 指向代理。代理只调整原编译器子进程 PATH。后续按同一实际 Chromium、媒体素材、网络和 TURN 测量 UDP、再协商、转发和恢复。
