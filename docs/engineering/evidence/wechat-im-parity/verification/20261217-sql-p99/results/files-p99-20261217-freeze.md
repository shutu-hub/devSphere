# SQL P99 — files

- run_id `20261217-freeze`; schema `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/reference/schema-files-0001-final-window.sql`; seed `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/scripts/seed_files.sql`
- temp DB `syncwave_verify_p99f_1c29647a`; started 2026-12-17T08:51:29Z; psql exit 0
- seed counts: files|100000, file_references|195000
- statement samples: 26000; complete=True; failures=0

| Query | Kind | n | p50 ms | p95 ms | p99 ms | max ms | Complete |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| files.point_read | read | 1000/1000 | 0.09 | 0.114 | 0.144 | 1.687 | True |
| files.batch_read_10 | read | 1000/1000 | 0.115 | 0.148 | 0.191 | 0.437 | True |
| files.file_state | read | 1000/1000 | 0.078 | 0.105 | 0.13 | 0.21 | True |
| files.insert_uploading | write_rollback | 1000/1000 | 0.126 | 0.16 | 0.218 | 0.46 | True |
| files.finalize_upload | write_rollback | 1000/1000 | 0.164 | 0.198 | 0.235 | 0.396 | True |
| files.mark_upload_failed | write_rollback | 1000/1000 | 0.153 | 0.19 | 0.235 | 0.288 | True |
| files.lock_file | write_rollback | 1000/1000 | 0.102 | 0.122 | 0.143 | 0.257 | True |
| files.lock_reference | write_rollback | 1000/1000 | 0.1 | 0.124 | 0.168 | 0.65 | True |
| files.insert_reference | write_rollback | 1000/1000 | 0.097 | 0.13 | 0.161 | 0.255 | True |
| files.reset_reference_reservation | write_rollback | 1000/1000 | 0.149 | 0.181 | 0.205 | 0.255 | True |
| files.confirm_reference | write_rollback | 1000/1000 | 0.15 | 0.18 | 0.215 | 0.368 | True |
| files.confirm_touch_file | write_rollback | 1000/1000 | 0.147 | 0.184 | 0.207 | 0.245 | True |
| files.release_reference | write_rollback | 1000/1000 | 0.119 | 0.147 | 0.174 | 0.297 | True |
| files.release_touch_files | write_rollback | 1000/1000 | 0.174 | 0.224 | 0.265 | 0.366 | True |
| files.release_scope | write_rollback | 1000/1000 | 0.192 | 0.247 | 0.369 | 0.679 | True |
| files.release_unconfirmed | write_rollback | 1000/1000 | 0.152 | 0.24 | 0.289 | 0.462 | True |
| files.select_unconfirmed | read | 1000/1000 | 0.217 | 0.332 | 0.406 | 2.071 | True |
| files.gc_deleting | read | 1000/1000 | 0.124 | 0.152 | 0.185 | 0.254 | True |
| files.gc_uploading | read | 1000/1000 | 0.147 | 0.183 | 0.244 | 0.417 | True |
| files.gc_ready_unbound | read | 1000/1000 | 12.767 | 15.228 | 20.916 | 45.818 | True |
| files.gc_ready_released | read | 1000/1000 | 7.41 | 8.343 | 8.795 | 10.159 | True |
| files.gc_lock_row | write_rollback | 1000/1000 | 0.076 | 0.096 | 0.111 | 0.273 | True |
| files.gc_reference_exists | write_rollback | 1000/1000 | 0.085 | 0.104 | 0.117 | 0.135 | True |
| files.gc_mark_deleting | write_rollback | 1000/1000 | 0.139 | 0.173 | 0.195 | 0.232 | True |
| files.gc_delete_row | write_rollback | 1000/1000 | 0.066 | 0.087 | 0.097 | 0.139 | True |
| files.startup_metadata | read | 1000/1000 | 0.089 | 0.113 | 0.131 | 1.34 | True |
