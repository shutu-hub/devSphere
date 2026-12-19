# SQL P99 — files

- run_id `20261217-v4final`; schema `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/reference/schema-files-0001-final-window.sql`; seed `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/scripts/seed_files.sql`
- temp DB `syncwave_verify_p99f_3ed1c75b`; started 2026-12-17T08:39:13Z; psql exit 0
- seed counts: files|100000, file_references|195000
- statement samples: 26000; complete=True; failures=0

| Query | Kind | n | p50 ms | p95 ms | p99 ms | max ms | Complete |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| files.point_read | read | 1000/1000 | 0.076 | 0.099 | 0.113 | 1.381 | True |
| files.batch_read_10 | read | 1000/1000 | 0.102 | 0.13 | 0.147 | 0.366 | True |
| files.file_state | read | 1000/1000 | 0.059 | 0.082 | 0.093 | 0.137 | True |
| files.insert_uploading | write_rollback | 1000/1000 | 0.099 | 0.131 | 0.158 | 0.348 | True |
| files.finalize_upload | write_rollback | 1000/1000 | 0.141 | 0.179 | 0.225 | 0.65 | True |
| files.mark_upload_failed | write_rollback | 1000/1000 | 0.135 | 0.172 | 0.194 | 0.258 | True |
| files.lock_file | write_rollback | 1000/1000 | 0.089 | 0.113 | 0.131 | 0.154 | True |
| files.lock_reference | write_rollback | 1000/1000 | 0.095 | 0.124 | 0.134 | 0.674 | True |
| files.insert_reference | write_rollback | 1000/1000 | 0.091 | 0.126 | 0.153 | 0.212 | True |
| files.reset_reference_reservation | write_rollback | 1000/1000 | 0.131 | 0.164 | 0.192 | 4.63 | True |
| files.confirm_reference | write_rollback | 1000/1000 | 0.147 | 0.187 | 0.229 | 0.34 | True |
| files.confirm_touch_file | write_rollback | 1000/1000 | 0.141 | 0.176 | 0.212 | 0.407 | True |
| files.release_reference | write_rollback | 1000/1000 | 0.095 | 0.12 | 0.139 | 0.26 | True |
| files.release_touch_files | write_rollback | 1000/1000 | 0.157 | 0.204 | 0.247 | 0.922 | True |
| files.release_scope | write_rollback | 1000/1000 | 0.16 | 0.201 | 0.243 | 0.659 | True |
| files.release_unconfirmed | write_rollback | 1000/1000 | 0.101 | 0.129 | 0.144 | 0.191 | True |
| files.select_unconfirmed | read | 1000/1000 | 0.175 | 0.212 | 0.25 | 1.529 | True |
| files.gc_deleting | read | 1000/1000 | 0.099 | 0.129 | 0.158 | 0.231 | True |
| files.gc_uploading | read | 1000/1000 | 0.131 | 0.164 | 0.184 | 0.412 | True |
| files.gc_ready_unbound | read | 1000/1000 | 11.002 | 14.041 | 16.932 | 23.533 | True |
| files.gc_ready_released | read | 1000/1000 | 8.695 | 17.449 | 22.553 | 34.462 | True |
| files.gc_lock_row | write_rollback | 1000/1000 | 0.094 | 0.114 | 0.129 | 0.151 | True |
| files.gc_reference_exists | write_rollback | 1000/1000 | 0.103 | 0.125 | 0.147 | 0.173 | True |
| files.gc_mark_deleting | write_rollback | 1000/1000 | 0.169 | 0.21 | 0.236 | 0.479 | True |
| files.gc_delete_row | write_rollback | 1000/1000 | 0.085 | 0.112 | 0.131 | 0.183 | True |
| files.startup_metadata | read | 1000/1000 | 0.118 | 0.147 | 0.168 | 1.671 | True |
