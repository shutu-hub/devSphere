# ID Generator 1/5/10×100k Budget / ID Negative Baseline — 状态与精确 blocker

日期：2026-12-17（UTC）；owner：`verify-performance`。依据 lead Phase-2 范围：本项目最终验收在 BIGINT 基线；旧 UUID DB-rejection 日志 waived/unverified；S7/P1 旧最终验收不执行/不宣称；ID generator 1/5/10×100k 预算与 ID negative baseline 作为低风险验证候选，如不可行则记录 blocked。

## 当前结论：**blocked（未执行；不伪造数字）**

- 仓库当前没有现成的 ID generator 1/5/10×100k budget 脚本或 ID 专项 negative baseline 文档/脚本；既有证据是 Cargo 单元/集成测试（Sonyflake 布局、并发唯一性、时钟回拨处理等）与接口级预算，并非对 generator 独立 100k 样本的 1/5/10 档基准。
- 直接构造 Rust 基准/负向测试需要编译 `syncwave-platform`/测试目标。lead 明确本阶段**禁止写入共享 `/target` 卷**；必须在隔离 `CARGO_TARGET_DIR`（如临时容器 `/tmp/target` 或宿主隔离目录）构建运行。本轮最终性能窗口/Phase 2 准备期间未进行隔离构建（避免占用/影响共享构建资源与时间），因此没有真实结果。
- 可选低成本替代（未执行，需 lead/最终 Agent 决定是否值得）：
  1. 在孤立 Rust 容器内 `CARGO_TARGET_DIR=/tmp/target` 运行一个 verification-only Rust test/示例（调用 `syncwave_platform::id::IdGenerator` 生成 1/5/10 档各 100k ID，记录唯一性/单调/时间片/吞吐/失败；负向覆盖 0、前导零、UUID、溢出、>2^53 数字 JSON 拒绝等）。需要新增验证专用 crate/test 文件或示例（不得修改产品代码）；构建依赖/耗时记录。
  2. 纯接口替代：通过真实服务在高并发下生成 100k 用户/房间/消息/ID（会显著写入 live 数据，且测的是端到端而非 generator），不建议作为 generator 预算替代，且不得在当前 hold 内执行。
- 该 blocker 不影响本轮已完成的 SQL/HTTP/字节/故障准备；最终独立验收仍需明确记录该候选为未验证/waived 或另派窗口。

## 相关范围裁决（lead 2026-12-17）

- 本项目最终验收基于 BIGINT 当前基线；旧 UUID DB-rejection 日志 **waived/unverified**（旧 DB 经用户授权销毁，无法重演；pre-reset 快照仍存在）。
- S7/P1 旧最终验收 **不执行/不宣称**；Phase 2 不运行 S7（不在本轮范围）。
- 本 owner 不单方面 waive 其它 ID/验收项；不修改 OpenSpec tasks。
