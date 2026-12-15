package com.shutu.im.application;

/**
 * 翻译能力适配器 SPI。
 * <p>
 * 实现方不得把原文直接当译文返回；失败必须抛出明确的 {@code ImProtocolException}，
 * 由上层映射为 TRANSLATION_* 错误码，禁止静默回退原文。
 */
public interface TranslationProvider {

    String name();

    String version();

    TranslationResult translate(String text, String targetLanguage);

    record TranslationResult(String translatedText, String sourceLanguage) {
    }
}
