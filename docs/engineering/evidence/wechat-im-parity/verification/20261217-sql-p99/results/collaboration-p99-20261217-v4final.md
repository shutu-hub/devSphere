# SQL P99 — collaboration

- run_id `20261217-v4final`; schema `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/reference/schema-collaboration-0007-final-window.sql`; seed `docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/scripts/seed_collaboration.sql`
- temp DB `syncwave_verify_p99c_1cbc8e9d`; started 2026-12-17T08:38:53Z; psql exit 0
- seed counts: outbox_events|0, room_pairs|20000, rooms|23001, user_sticker_favorites|75001, user_blocks|100100, contact_remarks|100000, friend_requests|100120, friendships|251000, room_members|303500, messages|1000000
- statement samples: 37000; complete=True; failures=0

| Query | Kind | n | p50 ms | p95 ms | p99 ms | max ms | Complete |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| collab.sync.contacts.page | read | 1000/1000 | 0.318 | 0.38 | 0.452 | 37.816 | True |
| collab.sync.contacts.page_cursor | read | 1000/1000 | 0.43 | 0.752 | 0.945 | 1.151 | True |
| collab.sync.friend_requests.page | read | 1000/1000 | 0.508 | 0.849 | 1.026 | 5.876 | True |
| collab.sync.blocks.page | read | 1000/1000 | 0.128 | 0.173 | 0.219 | 5.37 | True |
| collab.rooms.list.heavy_owner | read | 1000/1000 | 0.794 | 1.093 | 1.521 | 4.397 | True |
| collab.rooms.detail | read | 1000/1000 | 0.311 | 0.388 | 0.521 | 1.597 | True |
| collab.members.list.500_group | read | 1000/1000 | 0.148 | 0.182 | 0.207 | 0.311 | True |
| collab.members.snapshot.members_500 | read | 1000/1000 | 0.32 | 0.453 | 0.53 | 0.78 | True |
| collab.members.snapshot.room_for_share | write_rollback | 1000/1000 | 0.075 | 0.111 | 0.136 | 0.193 | True |
| collab.send.lock_room_for_update | write_rollback | 1000/1000 | 0.091 | 0.118 | 0.163 | 0.19 | True |
| collab.send.active_member | read | 1000/1000 | 0.103 | 0.134 | 0.158 | 10.712 | True |
| collab.send.friendship_exists | read | 1000/1000 | 0.09 | 0.115 | 0.139 | 0.346 | True |
| collab.send.block_exists_either_direction | read | 1000/1000 | 0.11 | 0.142 | 0.165 | 5.441 | True |
| collab.send.room_pairs_by_room | read | 1000/1000 | 0.061 | 0.089 | 0.104 | 0.391 | True |
| collab.send.rooms_seq_update | write_rollback | 1000/1000 | 0.162 | 0.202 | 0.245 | 13.028 | True |
| collab.send.message_insert | write_rollback | 1000/1000 | 0.128 | 0.18 | 0.215 | 2.283 | True |
| collab.send.room_event_insert | write_rollback | 1000/1000 | 0.05 | 0.075 | 0.1 | 0.897 | True |
| collab.send.last_read_update | write_rollback | 1000/1000 | 0.151 | 0.199 | 0.24 | 0.97 | True |
| collab.send.outbox_message_insert | write_rollback | 1000/1000 | 0.117 | 0.161 | 0.197 | 0.572 | True |
| collab.invite.max_epoch | read | 1000/1000 | 0.123 | 0.159 | 0.182 | 0.975 | True |
| collab.invite.member_insert | write_rollback | 1000/1000 | 0.108 | 0.145 | 0.167 | 0.268 | True |
| collab.invite.rooms_acl_bump | write_rollback | 1000/1000 | 0.155 | 0.186 | 0.206 | 0.453 | True |
| collab.contacts.pending_pair_for_update | write_rollback | 1000/1000 | 0.11 | 0.138 | 0.155 | 4.839 | True |
| collab.contacts.remark_upsert | write_rollback | 1000/1000 | 0.09 | 0.117 | 0.135 | 0.803 | True |
| collab.contacts.block_insert | write_rollback | 1000/1000 | 0.068 | 0.094 | 0.118 | 7.112 | True |
| collab.contacts.friend_request_insert | write_rollback | 1000/1000 | 0.111 | 0.146 | 0.18 | 4.415 | True |
| collab.pin.update | write_rollback | 1000/1000 | 0.162 | 0.204 | 0.233 | 0.29 | True |
| collab.grants.message_facts | read | 1000/1000 | 0.463 | 0.54 | 0.595 | 1.218 | True |
| collab.grants.room_avatar_facts | read | 1000/1000 | 0.321 | 0.38 | 0.426 | 0.508 | True |
| collab.stickers.favorite_point_read | read | 1000/1000 | 0.078 | 0.107 | 0.141 | 0.318 | True |
| collab.stickers.favorite_active_exists | read | 1000/1000 | 0.093 | 0.12 | 0.15 | 0.197 | True |
| collab.stickers.favorite_upsert_higher_version | write_rollback | 1000/1000 | 0.125 | 0.166 | 0.236 | 0.287 | True |
| collab.stickers.favorite_remove_update | write_rollback | 1000/1000 | 0.126 | 0.167 | 0.202 | 0.26 | True |
| collab.stickers.favorite_verify_batch | read | 1000/1000 | 0.259 | 0.337 | 0.437 | 1.145 | True |
| collab.stickers.sync.page_hot | read | 1000/1000 | 0.112 | 0.142 | 0.17 | 0.252 | True |
| collab.stickers.grant_active_filter | read | 1000/1000 | 0.128 | 0.165 | 0.223 | 0.528 | True |
| collab.stickers.source_message_visible | read | 1000/1000 | 0.345 | 0.427 | 0.475 | 0.761 | True |

Overhead probe: `{"log_off": {"count": 1000, "min_ms": 0.065, "p50_ms": 0.092, "p95_ms": 0.134, "p99_ms": 0.16, "max_ms": 1.887, "mean_ms": 0.099}, "log_on": {"count": 1000, "min_ms": 0.076, "p50_ms": 0.127, "p95_ms": 0.165, "p99_ms": 0.19, "max_ms": 1.237, "mean_ms": 0.128}, "p50_delta_ms": 0.035, "p99_delta_ms": 0.03}`
