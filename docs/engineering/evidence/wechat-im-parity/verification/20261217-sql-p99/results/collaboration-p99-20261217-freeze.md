# SQL P99 — collaboration

- run_id `20261217-freeze`; schema `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/reference/schema-collaboration-0007-final-window.sql`; seed `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/scripts/seed_collaboration.sql`
- temp DB `syncwave_verify_p99c_b93921b0`; started 2026-12-17T08:51:05Z; psql exit 0
- seed counts: outbox_events|0, room_pairs|20000, rooms|23001, user_sticker_favorites|75001, user_blocks|100100, contact_remarks|100000, friend_requests|100120, friendships|251000, room_members|303500, messages|1000000
- statement samples: 37000; complete=True; failures=0

| Query | Kind | n | p50 ms | p95 ms | p99 ms | max ms | Complete |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| collab.sync.contacts.page | read | 1000/1000 | 0.307 | 0.393 | 0.521 | 4.429 | True |
| collab.sync.contacts.page_cursor | read | 1000/1000 | 0.383 | 0.474 | 0.606 | 0.999 | True |
| collab.sync.friend_requests.page | read | 1000/1000 | 0.455 | 0.534 | 0.833 | 1.837 | True |
| collab.sync.blocks.page | read | 1000/1000 | 0.124 | 0.171 | 0.215 | 0.581 | True |
| collab.rooms.list.heavy_owner | read | 1000/1000 | 0.815 | 1.37 | 2.018 | 3.67 | True |
| collab.rooms.detail | read | 1000/1000 | 0.375 | 0.56 | 0.869 | 1.731 | True |
| collab.members.list.500_group | read | 1000/1000 | 0.172 | 0.245 | 0.318 | 0.462 | True |
| collab.members.snapshot.members_500 | read | 1000/1000 | 0.459 | 0.799 | 0.906 | 1.137 | True |
| collab.members.snapshot.room_for_share | write_rollback | 1000/1000 | 0.1 | 0.142 | 0.175 | 0.222 | True |
| collab.send.lock_room_for_update | write_rollback | 1000/1000 | 0.129 | 0.19 | 0.229 | 0.329 | True |
| collab.send.active_member | read | 1000/1000 | 0.138 | 0.191 | 0.221 | 0.924 | True |
| collab.send.friendship_exists | read | 1000/1000 | 0.112 | 0.148 | 0.188 | 0.378 | True |
| collab.send.block_exists_either_direction | read | 1000/1000 | 0.153 | 0.258 | 0.329 | 0.588 | True |
| collab.send.room_pairs_by_room | read | 1000/1000 | 0.114 | 0.202 | 0.317 | 0.639 | True |
| collab.send.rooms_seq_update | write_rollback | 1000/1000 | 0.211 | 0.31 | 0.394 | 1.428 | True |
| collab.send.message_insert | write_rollback | 1000/1000 | 0.133 | 0.172 | 0.2 | 1.372 | True |
| collab.send.room_event_insert | write_rollback | 1000/1000 | 0.055 | 0.084 | 0.105 | 0.796 | True |
| collab.send.last_read_update | write_rollback | 1000/1000 | 0.172 | 0.228 | 0.276 | 0.987 | True |
| collab.send.outbox_message_insert | write_rollback | 1000/1000 | 0.152 | 0.208 | 0.272 | 0.637 | True |
| collab.invite.max_epoch | read | 1000/1000 | 0.15 | 0.189 | 0.253 | 0.742 | True |
| collab.invite.member_insert | write_rollback | 1000/1000 | 0.139 | 0.188 | 0.239 | 0.297 | True |
| collab.invite.rooms_acl_bump | write_rollback | 1000/1000 | 0.176 | 0.223 | 0.328 | 0.537 | True |
| collab.contacts.pending_pair_for_update | write_rollback | 1000/1000 | 0.112 | 0.135 | 0.166 | 0.36 | True |
| collab.contacts.remark_upsert | write_rollback | 1000/1000 | 0.102 | 0.132 | 0.159 | 0.833 | True |
| collab.contacts.block_insert | write_rollback | 1000/1000 | 0.066 | 0.09 | 0.113 | 0.457 | True |
| collab.contacts.friend_request_insert | write_rollback | 1000/1000 | 0.116 | 0.151 | 0.191 | 1.125 | True |
| collab.pin.update | write_rollback | 1000/1000 | 0.179 | 0.235 | 0.274 | 0.771 | True |
| collab.grants.message_facts | read | 1000/1000 | 0.52 | 0.638 | 0.733 | 1.109 | True |
| collab.grants.room_avatar_facts | read | 1000/1000 | 0.364 | 0.436 | 0.477 | 0.58 | True |
| collab.stickers.favorite_point_read | read | 1000/1000 | 0.069 | 0.096 | 0.12 | 0.907 | True |
| collab.stickers.favorite_active_exists | read | 1000/1000 | 0.08 | 0.107 | 0.121 | 0.142 | True |
| collab.stickers.favorite_upsert_higher_version | write_rollback | 1000/1000 | 0.121 | 0.149 | 0.176 | 0.297 | True |
| collab.stickers.favorite_remove_update | write_rollback | 1000/1000 | 0.135 | 0.165 | 0.232 | 0.343 | True |
| collab.stickers.favorite_verify_batch | read | 1000/1000 | 0.269 | 0.32 | 0.383 | 1.187 | True |
| collab.stickers.sync.page_hot | read | 1000/1000 | 0.121 | 0.148 | 0.176 | 0.271 | True |
| collab.stickers.grant_active_filter | read | 1000/1000 | 0.145 | 0.178 | 0.213 | 0.279 | True |
| collab.stickers.source_message_visible | read | 1000/1000 | 0.358 | 0.419 | 0.498 | 0.659 | True |

Overhead probe: `{"log_off": {"count": 1000, "min_ms": 0.074, "p50_ms": 0.13, "p95_ms": 0.204, "p99_ms": 0.254, "max_ms": 2.949, "mean_ms": 0.136}, "log_on": {"count": 1000, "min_ms": 0.063, "p50_ms": 0.146, "p95_ms": 0.248, "p99_ms": 0.333, "max_ms": 1.311, "mean_ms": 0.155}, "p50_delta_ms": 0.016, "p99_delta_ms": 0.079}`
