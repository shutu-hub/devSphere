package com.shutu.im.migration;

import java.nio.file.Files;
import java.nio.file.Path;
import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;
import java.sql.Timestamp;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Properties;
import java.util.Set;
import java.util.concurrent.atomic.AtomicLong;

/**
 * 历史消息回填 / 对账工具。
 * <p>
 * 默认不自动运行。必须显式传入 {@code --mode=dry-run|execute}。
 * <pre>
 * java -cp ... com.shutu.im.migration.ImLegacyMessageBackfillJob \
 *   --jdbc-url=jdbc:mysql://127.0.0.1:3307/im_phase1 \
 *   --user=im --password=*** \
 *   --mode=dry-run \
 *   --report-dir=./tmp/im-backfill
 * </pre>
 * 退出码：0 成功且无阻断异常；2 参数错误；3 对账/异常数据阻断；4 SQL 失败。
 */
public final class ImLegacyMessageBackfillJob {

    public static final String[] HOT_TABLES = {
            "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2"
    };
    public static final String ARCHIVE_TABLE = "dev_sphere_message_archive";

    private static final Comparator<LegacyRow> STABLE_ORDER = Comparator
            .comparing((LegacyRow r) -> r.createTime, Comparator.nullsFirst(Timestamp::compareTo))
            .thenComparingInt(r -> r.archive ? 0 : 1)
            .thenComparing(r -> r.sourceTable)
            .thenComparingLong(r -> r.legacyPk);

    private final String jdbcUrl;
    private final String user;
    private final String password;
    private final Mode mode;
    private final int batchRooms;
    private final Long resumeAfterRoomId;
    private final Path reportDir;
    private final AtomicLong idGenerator;

    public enum Mode {DRY_RUN, EXECUTE}

    public ImLegacyMessageBackfillJob(String jdbcUrl, String user, String password, Mode mode,
                                      int batchRooms, Long resumeAfterRoomId, Path reportDir,
                                      long idSeed) {
        this.jdbcUrl = Objects.requireNonNull(jdbcUrl);
        this.user = user;
        this.password = password;
        this.mode = Objects.requireNonNull(mode);
        this.batchRooms = Math.max(1, batchRooms);
        this.resumeAfterRoomId = resumeAfterRoomId;
        this.reportDir = reportDir;
        this.idGenerator = new AtomicLong(idSeed);
    }

    public static void main(String[] args) throws Exception {
        Map<String, String> opts = parseArgs(args);
        if (!opts.containsKey("jdbc-url") || !opts.containsKey("mode")) {
            System.err.println("Required: --jdbc-url=... --mode=dry-run|execute [--user=] [--password=] "
                    + "[--batch-rooms=20] [--resume-after-room-id=] [--report-dir=] [--id-seed=]");
            System.exit(2);
        }
        Mode mode = Mode.valueOf(opts.get("mode").toUpperCase(Locale.ROOT).replace('-', '_'));
        Path reportDir = Path.of(opts.getOrDefault("report-dir", "tmp/im-backfill"));
        Files.createDirectories(reportDir);
        long idSeed = Long.parseLong(opts.getOrDefault("id-seed", String.valueOf(System.currentTimeMillis())));
        Long resume = opts.containsKey("resume-after-room-id")
                ? Long.parseLong(opts.get("resume-after-room-id")) : null;
        ImLegacyMessageBackfillJob job = new ImLegacyMessageBackfillJob(
                opts.get("jdbc-url"),
                opts.getOrDefault("user", "root"),
                opts.getOrDefault("password", ""),
                mode,
                Integer.parseInt(opts.getOrDefault("batch-rooms", "20")),
                resume,
                reportDir,
                idSeed
        );
        System.exit(job.run());
    }

    public int run() {
        List<String> blocking = new ArrayList<>();
        List<String> warnings = new ArrayList<>();
        try (Connection conn = open()) {
            conn.setAutoCommit(false);
            ensureSupportTables(conn);
            ensureColumnsPresent(conn, blocking);
            if (!blocking.isEmpty()) {
                writeReport("blocking.txt", blocking);
                return 3;
            }
            idGenerator.set(Math.max(idGenerator.get(), maxServerMsgId(conn) + 1));

            List<Long> roomIds = listRooms(conn);
            int processed = 0;
            for (Long roomId : roomIds) {
                if (resumeAfterRoomId != null && roomId <= resumeAfterRoomId) {
                    continue;
                }
                RoomResult result = processRoom(conn, roomId);
                blocking.addAll(result.blocking);
                warnings.addAll(result.warnings);
                if (!result.blocking.isEmpty()) {
                    conn.rollback();
                    saveProgress(conn, roomId, "BLOCKED", result.messagesTouched, result.detail);
                    conn.commit();
                    writeReport("blocking.txt", blocking);
                    writeReport("warnings.txt", warnings);
                    return 3;
                }
                if (mode == Mode.EXECUTE) {
                    conn.commit();
                } else {
                    conn.rollback();
                    saveProgress(conn, roomId, "DRY_RUN_OK", result.messagesTouched, result.detail);
                    conn.commit();
                }
                processed++;
                if (processed % batchRooms == 0) {
                    System.out.println("progress rooms=" + processed + " lastRoom=" + roomId + " mode=" + mode);
                }
            }
            ReconcileReport reconcile = reconcile(conn);
            blocking.addAll(reconcile.blocking);
            warnings.addAll(reconcile.warnings);
            writeReport("blocking.txt", blocking);
            writeReport("warnings.txt", warnings);
            writeReport("reconcile.txt", List.of(reconcile.summary));
            if (!blocking.isEmpty()) {
                return 3;
            }
            System.out.println("DONE mode=" + mode + " rooms=" + processed + " " + reconcile.summary);
            return 0;
        } catch (Exception e) {
            e.printStackTrace(System.err);
            return 4;
        }
    }

    private Connection open() throws SQLException {
        Properties props = new Properties();
        props.setProperty("user", user);
        props.setProperty("password", password == null ? "" : password);
        props.setProperty("useSSL", "false");
        props.setProperty("allowPublicKeyRetrieval", "true");
        props.setProperty("characterEncoding", "utf8");
        return DriverManager.getConnection(jdbcUrl, props);
    }

    private void ensureSupportTables(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_backfill_progress (
                      room_id BIGINT NOT NULL PRIMARY KEY,
                      status VARCHAR(32) NOT NULL,
                      messages_touched INT NOT NULL DEFAULT 0,
                      detail VARCHAR(1024) NULL,
                      updated_at TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3)
                        ON UPDATE CURRENT_TIMESTAMP(3)
                    )
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_legacy_msg_map (
                      room_id BIGINT NOT NULL,
                      source_table VARCHAR(64) NOT NULL,
                      legacy_pk BIGINT NOT NULL,
                      message_id BIGINT NOT NULL,
                      room_seq BIGINT NOT NULL,
                      PRIMARY KEY (room_id, source_table, legacy_pk),
                      UNIQUE KEY uk_room_message (room_id, message_id),
                      UNIQUE KEY uk_room_seq (room_id, room_seq)
                    )
                    """);
        }
        conn.commit();
    }

    private void ensureColumnsPresent(Connection conn, List<String> blocking) throws SQLException {
        for (String table : HOT_TABLES) {
            if (!tableExists(conn, table)) {
                blocking.add("missing physical table " + table);
                continue;
            }
            for (String col : List.of("room_seq", "message_version", "body_json", "search_text", "recalled_at")) {
                if (!columnExists(conn, table, col)) {
                    blocking.add("missing column " + table + "." + col + " (run V002 first)");
                }
            }
        }
        if (tableExists(conn, ARCHIVE_TABLE)) {
            for (String col : List.of("room_seq", "message_version", "body_json", "search_text", "recalled_at")) {
                if (!columnExists(conn, ARCHIVE_TABLE, col)) {
                    blocking.add("missing column " + ARCHIVE_TABLE + "." + col + " (run V002 first)");
                }
            }
        }
        if (!columnExists(conn, "dev_sphere_room", "last_message_seq")) {
            blocking.add("missing column dev_sphere_room.last_message_seq (run V002 first)");
        }
        if (!columnExists(conn, "dev_sphere_user_room_relate", "read_seq")) {
            blocking.add("missing column dev_sphere_user_room_relate.read_seq (run V003 first)");
        }
    }

    private List<Long> listRooms(Connection conn) throws SQLException {
        List<Long> ids = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement("SELECT id FROM dev_sphere_room ORDER BY id ASC");
             ResultSet rs = ps.executeQuery()) {
            while (rs.next()) {
                ids.add(rs.getLong(1));
            }
        }
        return ids;
    }

    private RoomResult processRoom(Connection conn, long roomId) throws SQLException {
        RoomResult result = new RoomResult();
        List<LegacyRow> rows = loadMergedHistory(conn, roomId);
        rows.sort(STABLE_ORDER);

        Map<String, Integer> tempKeyCount = new HashMap<>();
        for (LegacyRow row : rows) {
            if (row.tempId != null && !row.tempId.isBlank()) {
                String key = row.fromUid + "|" + row.tempId;
                tempKeyCount.merge(key, 1, Integer::sum);
            }
        }
        for (Map.Entry<String, Integer> e : tempKeyCount.entrySet()) {
            if (e.getValue() > 1) {
                result.blocking.add("room=" + roomId + " duplicate clientMessageId scope key " + e.getKey());
            }
        }

        boolean alreadyNumbered = rows.stream().anyMatch(r -> r.roomSeq != null);
        boolean partially = rows.stream().anyMatch(r -> r.roomSeq == null) && alreadyNumbered;
        if (partially) {
            result.blocking.add("room=" + roomId + " partial room_seq present; refuse silent renumber");
            return result;
        }

        Map<LegacyKey, Long> legacyToMessageId = new LinkedHashMap<>();
        Map<Long, Long> messageIdToSeq = new LinkedHashMap<>();
        long seq = 0;
        for (LegacyRow row : rows) {
            seq++;
            Long messageId = row.serverMsgId;
            if (messageId == null) {
                messageId = idGenerator.getAndIncrement();
                result.warnings.add("room=" + roomId + " source=" + row.sourceTable + " pk=" + row.legacyPk
                        + " missing server_msg_id -> assign " + messageId);
            }
            if (messageIdToSeq.containsKey(messageId)) {
                result.blocking.add("room=" + roomId + " duplicate messageId " + messageId);
                return result;
            }
            // 缺失 temp_id 时写入稳定 legacy 键，否则 V007 唯一约束对 NULL 无效
            if (row.tempId == null || row.tempId.isBlank()) {
                row.tempId = syntheticTempId(row.sourceTable, row.legacyPk);
                result.warnings.add("room=" + roomId + " source=" + row.sourceTable + " pk=" + row.legacyPk
                        + " missing temp_id -> assign " + row.tempId);
            }
            LegacyKey key = new LegacyKey(row.sourceTable, row.legacyPk);
            legacyToMessageId.put(key, messageId);
            long useSeq = alreadyNumbered ? row.roomSeq : seq;
            messageIdToSeq.put(messageId, useSeq);

            if (!alreadyNumbered) {
                if (mode == Mode.EXECUTE) {
                    updateMessageRow(conn, row, messageId, seq);
                }
                upsertMap(conn, roomId, row.sourceTable, row.legacyPk, messageId, seq);
            } else {
                if (mode == Mode.EXECUTE && (row.tempId.startsWith("legacy:"))) {
                    // 已编号但仍缺真实 temp 时，补写 synthetic（仅当库中仍为空由 updateTempIfBlank 处理）
                    updateTempIfBlank(conn, row);
                }
                upsertMap(conn, roomId, row.sourceTable, row.legacyPk, messageId, row.roomSeq);
            }
            result.messagesTouched++;
        }

        convertRoomBoundaries(conn, roomId, rows, legacyToMessageId, messageIdToSeq, result);
        convertMemberBoundaries(conn, roomId, rows, legacyToMessageId, messageIdToSeq, result);
        result.detail = "messages=" + rows.size() + " numbered=" + (!alreadyNumbered);
        if (mode == Mode.EXECUTE && result.blocking.isEmpty()) {
            saveProgress(conn, roomId, "DONE", result.messagesTouched, result.detail);
        }
        return result;
    }

    private void convertRoomBoundaries(Connection conn, long roomId, List<LegacyRow> rows,
                                       Map<LegacyKey, Long> legacyToMessageId,
                                       Map<Long, Long> messageIdToSeq,
                                       RoomResult result) throws SQLException {
        Long lastMsgId;
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT last_msg_id FROM dev_sphere_room WHERE id=?")) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    result.blocking.add("room missing " + roomId);
                    return;
                }
                lastMsgId = (Long) rs.getObject(1);
            }
        }
        long lastSeq = 0L;
        Long lastServerId = null;
        if (lastMsgId != null) {
            ResolveOutcome outcome = resolveLegacyPkToSeq(lastMsgId, rows, legacyToMessageId, messageIdToSeq);
            if (outcome.ambiguous) {
                result.blocking.add("room=" + roomId + " last_msg_id=" + lastMsgId + " not uniquely explainable");
                return;
            }
            if (outcome.found) {
                lastSeq = outcome.seq;
                lastServerId = outcome.messageId;
            } else if (!rows.isEmpty()) {
                result.blocking.add("room=" + roomId + " last_msg_id=" + lastMsgId + " not found in hot/archive");
                return;
            }
        } else if (!rows.isEmpty()) {
            LegacyRow last = rows.get(rows.size() - 1);
            lastServerId = legacyToMessageId.get(new LegacyKey(last.sourceTable, last.legacyPk));
            lastSeq = messageIdToSeq.get(lastServerId);
        }
        if (mode == Mode.EXECUTE) {
            try (PreparedStatement ps = conn.prepareStatement(
                    "UPDATE dev_sphere_room SET last_message_seq=?, last_message_server_id=? WHERE id=?")) {
                ps.setLong(1, lastSeq);
                if (lastServerId == null) {
                    ps.setObject(2, null);
                } else {
                    ps.setLong(2, lastServerId);
                }
                ps.setLong(3, roomId);
                ps.executeUpdate();
            }
        }
    }

    private void convertMemberBoundaries(Connection conn, long roomId, List<LegacyRow> rows,
                                         Map<LegacyKey, Long> legacyToMessageId,
                                         Map<Long, Long> messageIdToSeq,
                                         RoomResult result) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT id, user_id, latest_read_msg_id, min_msg_id FROM dev_sphere_user_room_relate WHERE room_id=?")) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    long relateId = rs.getLong("id");
                    long userId = rs.getLong("user_id");
                    Long readId = (Long) rs.getObject("latest_read_msg_id");
                    Long minId = (Long) rs.getObject("min_msg_id");
                    long readSeq = 0L;
                    long minVisibleSeq = 0L;
                    if (readId != null && readId > 0) {
                        ResolveOutcome o = resolveLegacyPkToSeq(readId, rows, legacyToMessageId, messageIdToSeq);
                        if (o.ambiguous || !o.found) {
                            result.blocking.add("room=" + roomId + " user=" + userId
                                    + " latest_read_msg_id=" + readId + " not uniquely explainable");
                            continue;
                        }
                        readSeq = o.seq;
                    }
                    if (minId != null && minId > 0) {
                        if (minId >= Long.MAX_VALUE - 1000L) {
                            result.blocking.add("room=" + roomId + " user=" + userId
                                    + " min_msg_id looks like sentinel " + minId);
                            continue;
                        }
                        ResolveOutcome o = resolveLegacyPkToSeq(minId, rows, legacyToMessageId, messageIdToSeq);
                        if (o.ambiguous) {
                            result.blocking.add("room=" + roomId + " user=" + userId
                                    + " min_msg_id=" + minId + " ambiguous across shards");
                            continue;
                        }
                        if (o.found) {
                            minVisibleSeq = o.seq;
                        } else {
                            result.blocking.add("room=" + roomId + " user=" + userId
                                    + " min_msg_id=" + minId + " missing mapping");
                            continue;
                        }
                    }
                    if (mode == Mode.EXECUTE) {
                        try (PreparedStatement ups = conn.prepareStatement(
                                "UPDATE dev_sphere_user_room_relate SET read_seq=?, min_visible_seq=? WHERE id=?")) {
                            ups.setLong(1, readSeq);
                            ups.setLong(2, minVisibleSeq);
                            ups.setLong(3, relateId);
                            ups.executeUpdate();
                        }
                    }
                }
            }
        }
    }

    private ResolveOutcome resolveLegacyPkToSeq(long legacyPk, List<LegacyRow> rows,
                                                Map<LegacyKey, Long> legacyToMessageId,
                                                Map<Long, Long> messageIdToSeq) {
        List<LegacyRow> matches = rows.stream().filter(r -> r.legacyPk == legacyPk).toList();
        if (matches.isEmpty()) {
            if (messageIdToSeq.containsKey(legacyPk)) {
                return ResolveOutcome.found(legacyPk, messageIdToSeq.get(legacyPk));
            }
            return ResolveOutcome.notFound();
        }
        if (matches.size() > 1) {
            return ResolveOutcome.ambiguous();
        }
        LegacyRow row = matches.get(0);
        Long messageId = legacyToMessageId.get(new LegacyKey(row.sourceTable, row.legacyPk));
        return ResolveOutcome.found(messageId, messageIdToSeq.get(messageId));
    }

    private void updateMessageRow(Connection conn, LegacyRow row, long messageId, long seq) throws SQLException {
        String sql = "UPDATE " + row.sourceTable
                + " SET server_msg_id=?, room_seq=?, temp_id=?,"
                + " message_version=COALESCE(message_version,1),"
                + " body_json=COALESCE(body_json, JSON_OBJECT('text', IFNULL(content,''))),"
                + " search_text=COALESCE(search_text, content)"
                + " WHERE id=? AND room_id=?";
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setLong(1, messageId);
            ps.setLong(2, seq);
            ps.setString(3, row.tempId);
            ps.setLong(4, row.legacyPk);
            ps.setLong(5, row.roomId);
            int updated = ps.executeUpdate();
            if (updated != 1) {
                throw new SQLException("expected 1 update for " + row.sourceTable + "#" + row.legacyPk + " got " + updated);
            }
        }
    }

    private void updateTempIfBlank(Connection conn, LegacyRow row) throws SQLException {
        String sql = "UPDATE " + row.sourceTable
                + " SET temp_id=? WHERE id=? AND room_id=? AND (temp_id IS NULL OR temp_id='')";
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setString(1, row.tempId);
            ps.setLong(2, row.legacyPk);
            ps.setLong(3, row.roomId);
            ps.executeUpdate();
        }
    }

    static String syntheticTempId(String sourceTable, long legacyPk) {
        String id = "legacy:" + sourceTable + ":" + legacyPk;
        if (id.length() > 64) {
            id = "legacy:" + legacyPk + ":" + Integer.toHexString(sourceTable.hashCode());
        }
        return id.length() <= 64 ? id : id.substring(0, 64);
    }

    private void upsertMap(Connection conn, long roomId, String sourceTable, long legacyPk,
                           long messageId, long roomSeq) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_legacy_msg_map(room_id, source_table, legacy_pk, message_id, room_seq)
                VALUES(?,?,?,?,?)
                ON DUPLICATE KEY UPDATE message_id=VALUES(message_id), room_seq=VALUES(room_seq)
                """)) {
            ps.setLong(1, roomId);
            ps.setString(2, sourceTable);
            ps.setLong(3, legacyPk);
            ps.setLong(4, messageId);
            ps.setLong(5, roomSeq);
            ps.executeUpdate();
        }
    }

    private void saveProgress(Connection conn, long roomId, String status, int touched, String detail) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_backfill_progress(room_id, status, messages_touched, detail)
                VALUES(?,?,?,?)
                ON DUPLICATE KEY UPDATE status=VALUES(status), messages_touched=VALUES(messages_touched),
                  detail=VALUES(detail), updated_at=CURRENT_TIMESTAMP(3)
                """)) {
            ps.setLong(1, roomId);
            ps.setString(2, status);
            ps.setInt(3, touched);
            String d = detail == null ? null : detail.substring(0, Math.min(1000, detail.length()));
            ps.setString(4, d);
            ps.executeUpdate();
        }
    }

    private List<LegacyRow> loadMergedHistory(Connection conn, long roomId) throws SQLException {
        List<LegacyRow> rows = new ArrayList<>();
        for (String table : HOT_TABLES) {
            if (tableExists(conn, table)) {
                loadFromTable(conn, table, roomId, false, rows);
            }
        }
        if (tableExists(conn, ARCHIVE_TABLE)) {
            loadFromTable(conn, ARCHIVE_TABLE, roomId, true, rows);
        }
        return rows;
    }

    private void loadFromTable(Connection conn, String table, long roomId, boolean archive,
                               List<LegacyRow> rows) throws SQLException {
        String sql = "SELECT id, server_msg_id, temp_id, room_id, from_uid, content, create_time, room_seq FROM "
                + table + " WHERE room_id=?";
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    LegacyRow row = new LegacyRow();
                    row.sourceTable = table;
                    row.archive = archive;
                    row.legacyPk = rs.getLong("id");
                    row.serverMsgId = (Long) rs.getObject("server_msg_id");
                    row.tempId = rs.getString("temp_id");
                    row.roomId = rs.getLong("room_id");
                    row.fromUid = rs.getLong("from_uid");
                    row.content = rs.getString("content");
                    row.createTime = rs.getTimestamp("create_time");
                    Object seq = rs.getObject("room_seq");
                    row.roomSeq = seq == null ? null : ((Number) seq).longValue();
                    rows.add(row);
                }
            }
        }
    }

    private ReconcileReport reconcile(Connection conn) throws SQLException {
        ReconcileReport report = new ReconcileReport();
        long hot = 0;
        List<String> tables = new ArrayList<>(List.of(HOT_TABLES));
        if (tableExists(conn, ARCHIVE_TABLE)) {
            tables.add(ARCHIVE_TABLE);
        }
        for (String table : tables) {
            if (!tableExists(conn, table)) {
                continue;
            }
            long rows = count(conn, "SELECT COUNT(*) FROM " + table);
            if (!ARCHIVE_TABLE.equals(table)) {
                hot += rows;
            }
            if (mode == Mode.EXECUTE) {
                long missingSeq = count(conn, "SELECT COUNT(*) FROM " + table + " WHERE room_seq IS NULL");
                if (missingSeq > 0) {
                    report.blocking.add(table + " has " + missingSeq + " rows without room_seq");
                }
                long missingSid = count(conn, "SELECT COUNT(*) FROM " + table + " WHERE server_msg_id IS NULL");
                if (missingSid > 0) {
                    report.blocking.add(table + " has " + missingSid + " rows without server_msg_id");
                }
                long blankTemp = count(conn,
                        "SELECT COUNT(*) FROM " + table + " WHERE temp_id IS NULL OR temp_id=''");
                if (blankTemp > 0) {
                    report.blocking.add(table + " has " + blankTemp + " rows with blank temp_id");
                }
                long dup = count(conn, """
                        SELECT COUNT(*) FROM (
                          SELECT room_id, room_seq, COUNT(*) c FROM %s
                          WHERE room_seq IS NOT NULL GROUP BY room_id, room_seq HAVING c>1
                        ) t
                        """.formatted(table));
                if (dup > 0) {
                    report.blocking.add(table + " duplicate (room_id,room_seq) groups=" + dup);
                }
            }
        }
        long archive = tableExists(conn, ARCHIVE_TABLE)
                ? count(conn, "SELECT COUNT(*) FROM " + ARCHIVE_TABLE) : 0;
        long mapped = tableExists(conn, "im_legacy_msg_map")
                ? count(conn, "SELECT COUNT(*) FROM im_legacy_msg_map") : 0;
        if (mode == Mode.EXECUTE) {
            if (mapped < hot + archive) {
                report.blocking.add("im_legacy_msg_map incomplete versus hot+archive rows map="
                        + mapped + " expected>=" + (hot + archive));
            }
        } else {
            report.warnings.add("dry-run skipped room_seq completeness check; hot=" + hot
                    + " archive=" + archive);
        }
        report.summary = "hot=" + hot + " archive=" + archive + " mapped=" + mapped;
        return report;
    }

    private long maxServerMsgId(Connection conn) throws SQLException {
        long max = 0;
        for (String table : HOT_TABLES) {
            if (tableExists(conn, table)) {
                max = Math.max(max, count(conn, "SELECT IFNULL(MAX(server_msg_id),0) FROM " + table));
            }
        }
        if (tableExists(conn, ARCHIVE_TABLE)) {
            max = Math.max(max, count(conn, "SELECT IFNULL(MAX(server_msg_id),0) FROM " + ARCHIVE_TABLE));
        }
        return max;
    }

    private static long count(Connection conn, String sql) throws SQLException {
        try (Statement st = conn.createStatement(); ResultSet rs = st.executeQuery(sql)) {
            rs.next();
            return rs.getLong(1);
        }
    }

    private static boolean tableExists(Connection conn, String table) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema=DATABASE() AND table_name=?")) {
            ps.setString(1, table);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1) > 0;
            }
        }
    }

    private static boolean columnExists(Connection conn, String table, String column) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM information_schema.columns WHERE table_schema=DATABASE() AND table_name=? AND column_name=?")) {
            ps.setString(1, table);
            ps.setString(2, column);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1) > 0;
            }
        }
    }

    private void writeReport(String name, List<String> lines) throws Exception {
        Files.createDirectories(reportDir);
        Path file = reportDir.resolve(name);
        Files.write(file, lines);
        System.out.println("report => " + file.toAbsolutePath());
    }

    private static Map<String, String> parseArgs(String[] args) {
        Map<String, String> map = new HashMap<>();
        for (String arg : args) {
            if (arg.startsWith("--")) {
                int eq = arg.indexOf('=');
                if (eq > 2) {
                    map.put(arg.substring(2, eq), arg.substring(eq + 1));
                } else {
                    map.put(arg.substring(2), "true");
                }
            }
        }
        return map;
    }

    private static final class LegacyRow {
        String sourceTable;
        boolean archive;
        long legacyPk;
        Long serverMsgId;
        String tempId;
        long roomId;
        long fromUid;
        String content;
        Timestamp createTime;
        Long roomSeq;
    }

    private record LegacyKey(String sourceTable, long legacyPk) {
    }

    private static final class RoomResult {
        final List<String> blocking = new ArrayList<>();
        final List<String> warnings = new ArrayList<>();
        int messagesTouched;
        String detail;
    }

    private static final class ReconcileReport {
        final List<String> blocking = new ArrayList<>();
        final List<String> warnings = new ArrayList<>();
        String summary = "";
    }

    private static final class ResolveOutcome {
        final boolean found;
        final boolean ambiguous;
        final Long messageId;
        final long seq;

        private ResolveOutcome(boolean found, boolean ambiguous, Long messageId, long seq) {
            this.found = found;
            this.ambiguous = ambiguous;
            this.messageId = messageId;
            this.seq = seq;
        }

        static ResolveOutcome found(Long messageId, long seq) {
            return new ResolveOutcome(true, false, messageId, seq);
        }

        static ResolveOutcome notFound() {
            return new ResolveOutcome(false, false, null, 0);
        }

        static ResolveOutcome ambiguous() {
            return new ResolveOutcome(false, true, null, 0);
        }
    }
}
