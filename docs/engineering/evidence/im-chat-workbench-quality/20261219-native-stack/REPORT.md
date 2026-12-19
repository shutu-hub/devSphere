# 原生 Windows 隔离栈的表情与收发验证

2026-12-19，Windows PowerShell，`refactor` 工作树基点 `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。实现者自测。Rust 1.93.0 Windows GNU，Node 24.21.0（项目锁定 24.24.0），pnpm 10.10.0，Electron 45.7.0。

隔离栈使用 127.0.0.1 上各自服务端口 38101–38105（Identity、Collaboration、Gateway A、Gateway B、Files）、PostgreSQL 17.12（38132）、Redis 7.4.7 Windows MSYS2 移植（38379，AOF）、原生 NATS 2.11.8（38222，真实 JetStream，SHA 源码 `ec0d7e315a2c2a5101d56b9a832bf2e6dd722b6b`）、MinIO 原生由 `RELEASE.2025-07-23T15-54-02Z` 源码 `7ced9663e6a791fef9dc6be798ff24cda9c730ac` 构建（39000）。独立角色、库、桶、密码、ACL、16 个分片及实例 ID，真实 Seq、Persist、Push、Outbox 和 Files Worker。服务及部署脚本只操作隔离进程。[隔离服务启动参数](native-service.ps1)

## 经实测通过的范围

| 执行 | 结果 |
| --- | --- |
| `cargo check -p syncwave-files -p syncwave-collaboration -p syncwave-realtime --all-targets --locked --features syncwave-files/integration,syncwave-collaboration/integration` | Windows 原生编译检查退出 0；实际工作台候选服务另行构建并启动。 |
| `cargo test --locked -p syncwave-files --features integration --test schema_contract` | 真实 PostgreSQL，1/1。验证 Files 0004、五张业务表、BIGINT、无 FK 与目录最小角色权限。[日志](files-native-schema.log) |
| `pnpm lint`、`pnpm test`、`pnpm build`、Windows `electron-builder --win --x64 --dir` | 退出 0，Web 单测 123 项。[单测](unit.log) [打包](pack.log) |
| 从 `syncwave-web` 执行 `node --test '--test-name-pattern=real IndexedDB failure\|composer accepts a new draft' tests/chat-pending.e2e.mjs` | 打包程序在真实栈验证等待响应期间可输入、保存失败保留草稿、同一房间两条真实消息均入历史。[日志](native-compose-final-selftest.log) |
| `node --test --test-concurrency=1 tests/chat-sticker-catalog.e2e.mjs tests/chat-sticker-catalog-lifecycle.e2e.mjs tests/chat-message-boundary.e2e.mjs` | 3/3。两套共 24 张图片，通过打包 Electron 私聊、群聊收发、历史重读、收藏、最近使用、键盘及 390px 检查；真实 Files 请求断开后重试可恢复；单页最多 12 张实图，切换时验证旧 Blob URL 被释放。两个集合分页、重复发布 ID 稳定、撤下后新发送 409、旧键 ACK 可核对；旧历史仍可授权读取原 PNG，陌生人、清除会话者、退群者不拿到新授权。真实带转义 64 KiB 消息通过 JetStream、第二 Gateway 和 PG，65,537 字节返回 400 且历史只出现一条合法消息。[日志](native-catalog-final-selftest.log) |

测试执行时 `SYNCWAVE_TEST_IDENTITY_ENDPOINT`、`SYNCWAVE_TEST_COLLABORATION_ENDPOINT`、`SYNCWAVE_TEST_REALTIME_ENDPOINT`、`SYNCWAVE_TEST_REALTIME_B_ENDPOINT`、`SYNCWAVE_TEST_FILES_ENDPOINT` 指向上述端口。包测指定 `SYNCWAVE_TEST_EXECUTABLE`，目录撤下测试另外指定隔离环境的 `SYNCWAVE_TEST_STICKER_CATALOG_CONTROL`。该脚本放到隔离目录，凭据文件仅留在该目录。测试通过真实 Identity 注册临时夹具和真实好友关系。

| 被测产物 | SHA-256 |
| --- | --- |
| `resources/app.asar` | `47318ED7B49CD3A3EE7FCE92258E492D208FAAC95E04454C13C30BE339055FA1` |
| `files-server.exe` | `5E6A3FC2CFA292301F89D8472D02322932F1E161BD4B27ACE3F85C8E78D1CE35` |
| `files-sticker-catalog.exe` | `FB4A6D0050DA4A6E71018714DCE6CA94333F259EF9A5D30D1CC8E803F705805D` |
| `collaboration-server.exe` | `3EFC7E13E4D5386791A4E00C5D0B59E65AE02B773DA9F87109CEBA99B83EEA68` |
| `realtime-gateway.exe` | `5D8EEBB098BA510A3CD0A43BC403ADE6E24EBE266ED575074E449A77B5FAEDBE` |

## 已处理和待复验边界

- 初始 Windows 夹具沿用了少 `PEXPIRE` 的 Push ACL，启动时在租约续期阶段失败。隔离 Redis ACL 已恢复与当前 Compose 配置一致，16 个 Push shard 全部取得所有权。原设备在线环境未切换。
- 初始 E2E 两条消息已在 PG 持久化，历史在提交后清理 Redis 缓存的交接上返回 503。修复后缺失缓存会按相同上界重读一次短事务，保留真实缺失时的错误。普通历史和附件新授权也检查当前 `min_seq`。[修复后 Collaboration 构建](collaboration-candidate.log)
- 本轮为功能及权限验证。全量最终桌面同步、运行时待发状态检查、混合流量、500 在线设备/50 发送者、故障矩阵、Agent 和最终独立验收继续按各自任务。
