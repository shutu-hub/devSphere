# im-stickers — Files 运行时 SQL 变更清单（实现者自测）

基线：`docs/engineering/evidence/wechat-im-parity/im-files/files/SQL-INVENTORY.md`（F01–F20）。本变更不新增 Files 表/索引/迁移/NATS 资源/ACL；仅扩展 `sticker_favorite` 引用路径与未确认对账选择。完整复核与最终预算仍由独立验收执行。

| id | 变更/新增 | SQL / 行为 | 访问路径与实测（100k files；215k refs；20k 旧未确认 sticker_favorite 预留） |
| --- | --- | --- | --- |
| F15 | 修改 | `select_unconfirmed_for_reconcile` 的 `ref_type IN ('message','room_avatar','sticker_favorite')`，原 `ORDER BY created_at,file_id,ref_type,ref_id LIMIT $2` 与 horizon 条件不变 | `file_references_reserved_idx`，Limit 0.161ms，无 Seq Scan |
| F07/F08 | 复用（favorite 参数） | reserve 文件行锁 `files_pkey` + 复合主键引用行锁 `(file_id,'sticker_favorite',user_id)` `FOR UPDATE` | LockRows 0.118ms，`file_references_pkey` |
| F09 | 复用（favorite 参数） | 新 `sticker_favorite` 引用 INSERT（scope_id NULL、ref_version=favorite_version） | Insert 0.471ms，主键插入 |
| F10 | 复用（favorite 参数） | 更高版本 reserve 重置（scope_id=NULL、ref_version、confirmed_at=NULL、created_at=now()） | Update 0.240ms，`file_references_pkey` |
| F11a/F11b | 复用（favorite 参数） | confirm 事件：仅 `ref_version` 匹配且未确认时设置 `confirmed_at=now()`；命中后 touch `files.bound_at/updated_at` | Update 0.285ms / 0.407ms，`file_references_pkey`/`files_pkey` |
| F12a/F12b | 复用（favorite 参数） | release 事件：仅删除 `ref_version < 事件版本` 的引用并 touch `files.updated_at`；旧版本 release 不删高版本 | Delete 0.144ms + Update 0.428ms，`file_references_pkey`/`files_pkey` |
| F13 | 复用（不变） | room scope release：`WHERE scope_id=$1 AND ref_type IN ('message','room_avatar')`，**favorite（ref_type='sticker_favorite'，scope NULL）不被命中** | `file_references_scope_idx`（见 im-files 基线） |
| F16c/F16d | 复用（favorite 密度更高） | GC ready unbound/released 分支 + `NOT EXISTS file_references`；有效 favorite 引用阻止删除 | `files_gc_idx` + `file_references_pkey`，23.098ms / 18.759ms（100 条候选），无 Seq Scan |
| F04 | 复用 | 点查文件 fact（读取/grant 验证） | `files_pkey` Index Scan 0.109ms |

原始计划与汇总：`logs/explain/SUMMARY.md`、`logs/explain/*.json|*.raw.txt`；执行脚本 `scripts/explain_favorites.py`（临时库，`files/file_references/unconfirmed_favorites = 100000|215000|20000`，PostgreSQL 17）。写语句均在 `BEGIN ... ROLLBACK` 中采样，未污染数据。

未新增 Files SQL 形状：grant 本地验证不访问 DB 之外的新查询（仍使用 F04）；读授权仅检查 `files` 行事实（ready、安全位图），不查询 `file_references` 推断收藏，不访问 Collaboration DB。
