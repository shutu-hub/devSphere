package com.shutu.im.application;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * 自建/私有化翻译服务的 HTTP 适配器。
 * <p>
 * 契约：POST {endpoint}
 * <pre>
 * 请求 {"text":"...","targetLanguage":"zh-CN"}
 * 响应 {"translatedText":"...","sourceLanguage":"en"}
 * </pre>
 * 未配置 endpoint 时不可用；失败一律翻译为 TRANSLATION_UNAVAILABLE。
 */
public class HttpTranslationProvider implements TranslationProvider {

    private static final ObjectMapper MAPPER = new ObjectMapper();

    private final String endpoint;
    private final String version;
    private final Duration timeout;
    private final HttpClient client;

    public HttpTranslationProvider(String endpoint, String version, int timeoutMillis) {
        this.endpoint = endpoint;
        this.version = version == null || version.isBlank() ? "v1" : version;
        this.timeout = Duration.ofMillis(timeoutMillis > 0 ? timeoutMillis : 5000);
        this.client = HttpClient.newBuilder().connectTimeout(timeout).build();
    }

    @Override
    public String name() {
        return "local";
    }

    @Override
    public String version() {
        return version;
    }

    @Override
    public TranslationResult translate(String text, String targetLanguage) {
        if (endpoint == null || endpoint.isBlank()) {
            throw new ImProtocolException(ImErrorCode.TRANSLATION_UNAVAILABLE, "translation endpoint not configured");
        }
        try {
            Map<String, Object> payload = new LinkedHashMap<>();
            payload.put("text", text);
            payload.put("targetLanguage", targetLanguage);
            HttpRequest request = HttpRequest.newBuilder(URI.create(endpoint))
                    .timeout(timeout)
                    .header("Content-Type", "application/json")
                    .POST(HttpRequest.BodyPublishers.ofString(
                            MAPPER.writeValueAsString(payload), StandardCharsets.UTF_8))
                    .build();
            HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());
            if (response.statusCode() == 429) {
                throw new ImProtocolException(ImErrorCode.TRANSLATION_RATE_LIMITED, "translation rate limited");
            }
            if (response.statusCode() / 100 != 2) {
                throw new ImProtocolException(ImErrorCode.TRANSLATION_UNAVAILABLE,
                        "translation provider status " + response.statusCode());
            }
            JsonNode node = MAPPER.readTree(response.body());
            String translated = node.path("translatedText").asText(null);
            if (translated == null || translated.isBlank()) {
                throw new ImProtocolException(ImErrorCode.TRANSLATION_UNAVAILABLE, "empty translation response");
            }
            String source = node.path("sourceLanguage").asText(null);
            return new TranslationResult(translated, source);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.TRANSLATION_UNAVAILABLE,
                    "translation provider failed: " + ex.getClass().getSimpleName());
        }
    }
}
