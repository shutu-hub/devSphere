# Files 运行时 SQL 清单与访问路径（实现者自测）

范围：`syncwave-rust/services/files/src/store.rs` 中服务运行时使用的全部 SQL。迁移与测试/种子 SQL 不在运行时清单内。所有参数均为绑定参数；无动态标识符拼接、无 OFFSET、无跨库查询。文档与数字来自 Files 实现者自测，不是最终独立验收结论。

| id | 来源函数 | SQL 形状 | 期望访问路径 / 依据 |
| --- | --- | --- | --- |
| F01 | `insert_uploading` | `INSERT INTO files (id, owner_id, purpose, state, name) VALUES (...)`, state='uploading' | 主键插入 |
| F02 | `finalize_upload` | `UPDATE files SET content_type, size, width, height, has_thumbnail, state='ready', updated_at=now() WHERE id=$1 AND state='uploading'` | 主键定位 |
| F03 | `mark_upload_failed` | `UPDATE files SET state='deleting', updated_at=now() WHERE id=$1 AND state='uploading'` | 主键定位 |
| F04 | `get_file` / 读取/上传/核验 | `SELECT <FILE_COLUMNS> FROM files WHERE id=$1` | 主键点查 |
| F05 | `get_files` / metadata 批量 | `SELECT <FILE_COLUMNS> FROM files WHERE id=ANY($1)`（≤50 项） | 主键数组扫描（Bitmap/Index Scan） |
| F06 | `file_state` / orphan sweep | `SELECT state FROM files WHERE id=$1` | 主键点查 |
| F07 | `lock_file` / reserve、GC 行锁 | `SELECT <FILE_COLUMNS> FROM files WHERE id=$1 FOR UPDATE` | 主键行锁 |
| F08 | `lock_reference` / reserve | `SELECT ... FROM file_references WHERE file_id=$1 AND ref_type=$2 AND ref_id=$3 FOR UPDATE` | 复合主键行锁 |
| F09 | `insert_reference` / reserve | `INSERT INTO file_references (...) VALUES (..., confirmed_at=NULL, created_at=now())` | 复合主键插入 |
| F10 | `reset_reference_reservation` / 更高版本 reserve | `UPDATE file_references SET scope_id, ref_version, confirmed_at=NULL, created_at=now() WHERE 复合主键` | 复合主键更新 |
| F11 | `confirm_reference` / confirm 事件、reconcile active、scan | `UPDATE file_references SET confirmed_at=now() WHERE 复合主键 AND ref_version=$4 AND confirmed_at IS NULL`；命中后 `UPDATE files SET bound_at=COALESCE(bound_at, now()), updated_at=now() WHERE id=$1` | 复合主键更新；主键更新 |
| F12 | `release_reference` / release 事件 | `DELETE FROM file_references WHERE 复合主键 AND ref_version < $4 RETURNING file_id`；随后 `UPDATE files SET updated_at=now() WHERE id=ANY($1)` | 复合主键删除；主键数组更新 |
| F13 | `release_scope` / room scope 释放 | `DELETE FROM file_references WHERE scope_id=$1 AND ref_type IN ('message','room_avatar') RETURNING file_id`；随后 touch `files.updated_at` | `file_references_scope_idx (scope_id, file_id) WHERE scope_id IS NOT NULL` |
| F14 | `release_unconfirmed_matching` / reconcile inactive | `DELETE FROM file_references WHERE 复合主键 AND ref_version=$4 AND confirmed_at IS NULL RETURNING file_id`；随后 touch `files.updated_at` | 复合主键删除 |
| F15 | `select_unconfirmed_for_reconcile` | `SELECT ... FROM file_references WHERE confirmed_at IS NULL AND ref_type IN ('message','room_avatar') AND created_at <= now() - $1ms ORDER BY created_at, file_id, ref_type, ref_id LIMIT $2`（≤50） | `file_references_reserved_idx (created_at, file_id) WHERE confirmed_at IS NULL` + 小批量有界排序 |
| F16a-d | `gc_candidates` | 拆为四个有界索引分支：deleting（`state='deleting' ORDER BY updated_at,id LIMIT n`）；uploading（state+updated_at 宽限）；ready unbound（state+updated_at+`bound_at IS NULL`+`NOT EXISTS refs`）；ready released（state+updated_at+`NOT EXISTS refs`），各 `LIMIT 剩余批量`，应用层合并去重且总数≤batch | 分支均走 `files_gc_idx (state, updated_at, id)`，引用存在性走 `file_references_pkey`（前导 file_id）；避免跨状态 OR 导致的大表 Seq Scan/全量 anti-join |
| F17 | `mark_deleting_if_eligible` 锁行/引用检查 | `SELECT state,bound_at,updated_at FROM files WHERE id=$1 FOR UPDATE`；`SELECT EXISTS(SELECT 1 FROM file_references WHERE file_id=$1)`；命中后 `UPDATE files SET state='deleting', updated_at=now() WHERE id=$1` | 主键行锁 + 主键/引用索引存在性；与 reserve 文件行锁串行 |
| F18 | `delete_file_row` | `DELETE FROM files WHERE id=$1 AND state='deleting'` | 主键删除 |
| F19 | worker orphan sweep | 通过同一个 F06 逐对象核对 DB 行；对象列表只扫 `staging/`、`original/`、`thumbnail/` 前缀且每轮有界 | 对象存储 List，不涉及额外业务 SQL |
| F20 | 启动元数据校验 | `SELECT current_database(), current_user, rolsuper, rolcreatedb, rolcreaterole FROM pg_roles WHERE rolname=current_user` | 单行系统表点查 |

写路径事务：reserve 在一个事务内按 file_id 升序锁文件行（F07），再按请求顺序锁/写引用行（F08-F10）；单个失败整体回滚。事件 confirm/release 每事件一个短事务（F11/F12/F14）；scope release 单事务（F13）。GC 先 F16 取候选，再逐文件事务 F17 复验引用与宽限，随后删除对象，最后 F18 删行；对象删除失败保留 deleting 状态重试。

EXPLAIN/种子脚本与原始输出见 `scripts/explain_files.sh`、`logs/explain/`。最终 100k Files + 真实 MinIO 对象、1/5/10 并发 ≥1000 样本的 P99 性能预算由最终集成/独立验收执行；本清单不冒充该预算已通过。
