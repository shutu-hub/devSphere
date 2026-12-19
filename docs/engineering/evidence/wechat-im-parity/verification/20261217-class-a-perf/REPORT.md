# G2 类 A（独立房间/群 + pin）性能运行结果

日期：2026-12-17（UTC）；owner：`verify-performance`；状态：**freeze 后最终窗口已执行（label `final-a-1`）；本文件是验证 owner 的真实性能结果，不是最终独立验收结论。**

## 目的与分类

lead 2026-12-17 定义最终窗口二类负载：**类 A 接口级容量**（每个工作者独立房间/群/对象，核心接口 ≤50ms 适用于此类）与**类 B 单热房间竞争压力**（同房间并发写，报告 P99/吞吐/锁等待作为独立容量限制，不宣称满足核心目标）。本脚本用于类 A 的 `messages.send.direct_friend_gate`（自己的 direct 房间）、`rooms.members.invite_friend`（自己的 group 房间）、`rooms.list`（自己的用户，50 项满页）、`rooms.pin.set`（PUT /v1/rooms/{id}/pin，补齐 Pin API 写入接口）；与类 B 复现（`../20261217-g2-p99/`）分开保存，不混合结论。

## 执行结果（freeze 后最终窗口）

命令：`powershell.exe -NoProfile -ExecutionPolicy Bypass -File docs/engineering/evidence/wechat-im-parity/verification/20261217-class-a-perf/scripts/run_class_a_perf.ps1 -Label final-a-1 -Samples 1000 -Tiers 1,5,10`；**退出码 0**；started 08:42:34Z，elapsed 108.16s；12000/12000 有效样本、0 失败/超时；statuses 全为预期 200/201/204；无 lock waiter（max_lw=1 为 setup 过渡；max pending outbox=6180）；meta `logs/class-a-final-a-1.meta.txt`（Web/Electron 测试进程检测 false）。setup：21 个真实用户、20 对真实好友、530 个真实房间。

| 场景（每 worker 独立对象） | P50 @10 ms | P95 @10 ms | P99 @1 ms | P99 @5 ms | P99 @10 ms | @10 吞吐 rps |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A.messages.send.direct_independent_rooms | 9.577 | 13.515 | 11.416 | 10.770 | 16.455 | 998.7 |
| A.rooms.members.invite_friend_independent_groups | 12.143 | 17.657 | 11.848 | 16.540 | 21.633 | 432.0 |
| A.rooms.list.independent_users（50 项满页） | 8.215 | 12.486 | 9.916 | 10.595 | 15.216 | 1149.5 |
| A.rooms.pin.set（PUT pin） | 5.713 | 7.968 | 7.352 | 7.286 | 10.194 | 1687.5 |

全部场景 P99 ≤21.633ms（核心目标 ≤50ms；硬门槛 <100ms），`all_core_targets_met=true`、`all_hard_limits_met=true`。与类 B 热房间对照：同窗口类 B `messages.send@5=53.874ms`、`@10=76.261ms`、`invite@10=92.480ms`（exit 1，见 `../20261217-final-window/REPORT.md`）。本脚本结果不替代最终独立验收；类 B 结果必须同时保留。

## 尚未覆盖/限制

- 仅覆盖上述 4 个场景；pin 的其他端点、Files/Stickers/其他接口另见 `../20261217-final-window/REPORT.md` §4。
- Pin 场景在 5/10 档时部分 worker 的交替 target 可能变为 no-op/幂等路径（仍真实 HTTP 200）；不改变接口延迟含义。
- 测试数据（21 用户/530 房间/20 好友、消息与 pin 版本变更）保留在 live 测试库，无删除 API；最终窗口后需记录数据增量/隔离影响，不作为产品数据承诺。
- 共享宿主非独占（meta 记录 load/CPU）；窗口期间 Web live 测试被 lead hold，wrapper 未检测到测试进程；不能宣称独占主机。
- 脚本/日志：`scripts/class_a_perf.mjs`、`scripts/run_class_a_perf.ps1`、`logs/class-a-final-a-1.json|stderr.log|meta.txt|exit.txt`、`logs/lock-sampler-final-a-1.log`、`logs/lock-waiters-final-a-1.log`。完整证据复制到 `../20261217-final-window/logs/`。
