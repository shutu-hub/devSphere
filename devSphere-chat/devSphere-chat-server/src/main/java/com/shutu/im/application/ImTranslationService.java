package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImMessageLocator;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.protocol.ImActionRequests;
import com.shutu.im.protocol.ImActionViews;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.util.HexFormat;

/**
 * 消息翻译：可见性校验 → 缓存 → Provider → 回写缓存。
 * <p>
 * 默认 provider=disabled，即不对外发送任何私聊内容；只有显式配置私有化 endpoint 后才可用。
 * 任何失败都映射为明确错误码，禁止回退原文。
 */
@Service
public class ImTranslationService {

    private static final Logger log = LoggerFactory.getLogger(ImTranslationService.class);

    private final DataSource dataSource;
    private final ImProtocolCodec codec = new ImProtocolCodec();
    private final boolean enabled;
    private final int maxChars;
    private final TranslationProvider provider;

    public ImTranslationService(DataSource dataSource,
                                @Value("${im.message.action.translate.enabled:false}") boolean enabled,
                                @Value("${im.message.translate.provider:disabled}") String providerName,
                                @Value("${im.message.translate.max-chars:5000}") int maxChars,
                                @Value("${im.message.translate.endpoint:}") String endpoint,
                                @Value("${im.message.translate.provider-version:v1}") String providerVersion,
                                @Value("${im.message.translate.timeout-ms:5000}") int timeoutMs) {
        this.dataSource = dataSource;
        this.enabled = enabled;
        this.maxChars = maxChars > 0 ? maxChars : 5000;
        this.provider = "local".equalsIgnoreCase(providerName)
                ? new HttpTranslationProvider(endpoint, providerVersion, timeoutMs)
                : null;
    }

    public boolean available() {
        return enabled && provider != null;
    }

    @Transactional(rollbackFor = Exception.class)
    public ImActionViews.TranslationView translate(ImActor actor, String roomIdStr, String messageIdStr,
                                                   ImActionRequests.TranslateMessage request) {
        if (!enabled) {
            throw new ImProtocolException(ImErrorCode.TRANSLATION_DISABLED, "translation disabled");
        }
        if (provider == null) {
            throw new ImProtocolException(ImErrorCode.TRANSLATION_DISABLED, "translation provider not configured");
        }
        if (request == null || request.targetLanguage() == null || request.targetLanguage().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "targetLanguage required");
        }
        String targetLanguage = request.targetLanguage().trim().toUpperCase();
        if (targetLanguage.length() > 16) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "targetLanguage too long");
        }
        long roomId = parseId(roomIdStr, "roomId");
        long messageId = parseId(messageIdStr, "messageId");

        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            ImMessageLocator.MessageRow row = ImMessageLocator.find(conn, roomId, messageId);
            ImMessageVisibilityPolicy.requireVisible(conn, roomId, actor.userId(), row);

            String text = textOf(row);
            if (text.isBlank()) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "message has no translatable text");
            }
            if (text.length() > maxChars) {
                throw new ImProtocolException(ImErrorCode.TRANSLATION_CONTENT_TOO_LONG,
                        "message too long (max " + maxChars + ")");
            }
            String hash = sha256(text);

            Cached cached = readCache(conn, messageId, targetLanguage, hash);
            if (cached != null) {
                return new ImActionViews.TranslationView(Long.toString(messageId), targetLanguage,
                        cached.sourceLanguage(), cached.translatedText(), provider.name(), true,
                        row.messageVersion());
            }

            TranslationProvider.TranslationResult result = provider.translate(text, targetLanguage);
            writeCache(conn, messageId, targetLanguage, hash, result);
            return new ImActionViews.TranslationView(Long.toString(messageId), targetLanguage,
                    result.sourceLanguage(), result.translatedText(), provider.name(), false,
                    row.messageVersion());
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            log.warn("translation failed messageId={}", messageId, ex);
            throw new ImProtocolException(ImErrorCode.TRANSLATION_UNAVAILABLE,
                    "translation cache failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private Cached readCache(Connection conn, long messageId, String targetLanguage, String hash)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT source_language, translated_text FROM im_message_translation
                WHERE message_id=? AND target_language=? AND provider=? AND provider_version=? AND content_hash=?
                LIMIT 1
                """)) {
            ps.setLong(1, messageId);
            ps.setString(2, targetLanguage);
            ps.setString(3, provider.name());
            ps.setString(4, provider.version());
            ps.setString(5, hash);
            try (ResultSet rs = ps.executeQuery()) {
                if (rs.next()) {
                    return new Cached(rs.getString(1), rs.getString(2));
                }
                return null;
            }
        }
    }

    private void writeCache(Connection conn, long messageId, String targetLanguage, String hash,
                            TranslationProvider.TranslationResult result) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_message_translation
                (message_id, target_language, provider, provider_version, content_hash,
                 source_language, translated_text, created_at)
                VALUES (?,?,?,?,?,?,?,CURRENT_TIMESTAMP(3))
                ON DUPLICATE KEY UPDATE translated_text=VALUES(translated_text),
                                        source_language=VALUES(source_language)
                """)) {
            ps.setLong(1, messageId);
            ps.setString(2, targetLanguage);
            ps.setString(3, provider.name());
            ps.setString(4, provider.version());
            ps.setString(5, hash);
            ps.setString(6, result.sourceLanguage());
            ps.setString(7, result.translatedText());
            ps.executeUpdate();
        }
    }

    private String textOf(ImMessageLocator.MessageRow row) {
        try {
            if (row.bodyJson() != null && !row.bodyJson().isBlank()) {
                var node = codec.mapper().readTree(row.bodyJson());
                var body = node.has("body") ? node.get("body") : node;
                if (body.hasNonNull("text") && !body.get("text").asText().isBlank()) {
                    return body.get("text").asText();
                }
                if (body.hasNonNull("code") && !body.get("code").asText().isBlank()) {
                    return body.get("code").asText();
                }
            }
        } catch (Exception ignored) {
            // 回退 content
        }
        return row.content() == null ? "" : row.content();
    }

    private static String sha256(String value) {
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            return HexFormat.of().formatHex(md.digest(value.getBytes(StandardCharsets.UTF_8)));
        } catch (Exception ex) {
            throw new IllegalStateException("sha256 unavailable", ex);
        }
    }

    private static long parseId(String value, String field) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId(field, value));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    private record Cached(String sourceLanguage, String translatedText) {
    }
}
