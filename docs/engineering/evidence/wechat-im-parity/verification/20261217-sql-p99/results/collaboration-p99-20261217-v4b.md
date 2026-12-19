# SQL P99 — collaboration

- run_id `20261217-v4b`; schema `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/reference/schema-collaboration-0007.sql`; seed `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/scripts/seed_collaboration.sql`
- temp DB `syncwave_verify_p99c_a62ceb2b`; started 2026-12-17T08:31:34Z; psql exit 0
- seed counts: outbox_events|0, room_pairs|20000, rooms|23001, user_sticker_favorites|75001, user_blocks|100100, contact_remarks|100000, friend_requests|100120, friendships|251000, room_members|303500, messages|1000000
- statement samples: 37000; complete=True; failures=0

| Query | Kind | n | p50 ms | p95 ms | p99 ms | max ms | Complete |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| collab.sync.contacts.page | read | 1000/1000 | 0.307 | 0.358 | 0.405 | 3.534 | True |
| collab.sync.contacts.page_cursor | read | 1000/1000 | 0.396 | 0.47 | 0.741 | 1.499 | True |
| collab.sync.friend_requests.page | read | 1000/1000 | 0.457 | 0.525 | 0.637 | 2.463 | True |
| collab.sync.blocks.page | read | 1000/1000 | 0.125 | 0.154 | 0.199 | 6.152 | True |
| collab.rooms.list.heavy_owner | read | 1000/1000 | 0.774 | 1.046 | 1.739 | 10.205 | True |
| collab.rooms.detail | read | 1000/1000 | 0.354 | 0.432 | 0.717 | 0.898 | True |
| collab.members.list.500_group | read | 1000/1000 | 0.174 | 0.255 | 0.336 | 0.459 | True |
| collab.members.snapshot.members_500 | read | 1000/1000 | 0.34 | 0.419 | 0.633 | 0.774 | True |
| collab.members.snapshot.room_for_share | write_rollback | 1000/1000 | 0.088 | 0.116 | 0.16 | 0.208 | True |
| collab.send.lock_room_for_update | write_rollback | 1000/1000 | 0.106 | 0.138 | 0.178 | 0.248 | True |
| collab.send.active_member | read | 1000/1000 | 0.113 | 0.143 | 0.212 | 0.737 | True |
| collab.send.friendship_exists | read | 1000/1000 | 0.108 | 0.144 | 0.194 | 0.377 | True |
| collab.send.block_exists_either_direction | read | 1000/1000 | 0.151 | 0.241 | 0.281 | 0.42 | True |
| collab.send.room_pairs_by_room | read | 1000/1000 | 0.079 | 0.117 | 0.156 | 0.621 | True |
| collab.send.rooms_seq_update | write_rollback | 1000/1000 | 0.177 | 0.212 | 0.263 | 0.981 | True |
| collab.send.message_insert | write_rollback | 1000/1000 | 0.132 | 0.177 | 0.236 | 5.134 | True |
| collab.send.room_event_insert | write_rollback | 1000/1000 | 0.049 | 0.079 | 0.121 | 0.945 | True |
| collab.send.last_read_update | write_rollback | 1000/1000 | 0.166 | 0.23 | 0.267 | 4.201 | True |
| collab.send.outbox_message_insert | write_rollback | 1000/1000 | 0.16 | 0.292 | 0.349 | 0.643 | True |
| collab.invite.max_epoch | read | 1000/1000 | 0.186 | 0.327 | 0.364 | 0.899 | True |
| collab.invite.member_insert | write_rollback | 1000/1000 | 0.149 | 0.224 | 0.263 | 0.471 | True |
| collab.invite.rooms_acl_bump | write_rollback | 1000/1000 | 0.23 | 0.385 | 0.485 | 1.02 | True |
| collab.contacts.pending_pair_for_update | write_rollback | 1000/1000 | 0.143 | 0.223 | 0.259 | 0.472 | True |
| collab.contacts.remark_upsert | write_rollback | 1000/1000 | 0.124 | 0.165 | 0.205 | 0.545 | True |
| collab.contacts.block_insert | write_rollback | 1000/1000 | 0.093 | 0.141 | 0.169 | 0.38 | True |
| collab.contacts.friend_request_insert | write_rollback | 1000/1000 | 0.161 | 0.264 | 0.306 | 0.904 | True |
| collab.pin.update | write_rollback | 1000/1000 | 0.314 | 0.519 | 0.632 | 1.278 | True |
| collab.grants.message_facts | read | 1000/1000 | 0.782 | 1.533 | 1.79 | 2.557 | True |
| collab.grants.room_avatar_facts | read | 1000/1000 | 0.538 | 1.026 | 1.533 | 6.103 | True |
| collab.stickers.favorite_point_read | read | 1000/1000 | 0.127 | 0.189 | 0.238 | 0.964 | True |
| collab.stickers.favorite_active_exists | read | 1000/1000 | 0.136 | 0.204 | 0.244 | 0.366 | True |
| collab.stickers.favorite_upsert_higher_version | write_rollback | 1000/1000 | 0.184 | 0.282 | 0.329 | 0.52 | True |
| collab.stickers.favorite_remove_update | write_rollback | 1000/1000 | 0.181 | 0.228 | 0.262 | 0.476 | True |
| collab.stickers.favorite_verify_batch | read | 1000/1000 | 0.372 | 0.533 | 0.653 | 1.349 | True |
| collab.stickers.sync.page_hot | read | 1000/1000 | 0.163 | 0.206 | 0.239 | 0.273 | True |
| collab.stickers.grant_active_filter | read | 1000/1000 | 0.182 | 0.221 | 0.248 | 0.368 | True |
| collab.stickers.source_message_visible | read | 1000/1000 | 0.473 | 0.699 | 0.875 | 1.466 | True |

Overhead probe: `{"log_off": {"count": 1001, "min_ms": 0.074, "p50_ms": 0.121, "p95_ms": 0.162, "p99_ms": 0.226, "max_ms": 1.33, "mean_ms": 0.123}, "log_on": {"count": 1005, "min_ms": 0.046, "p50_ms": 0.142, "p95_ms": 0.186, "p99_ms": 0.243, "max_ms": 1.344, "mean_ms": 0.14}, "p50_delta_ms": 0.021, "p99_delta_ms": 0.017}`
