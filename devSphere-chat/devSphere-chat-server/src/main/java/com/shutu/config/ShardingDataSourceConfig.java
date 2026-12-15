package com.shutu.config;

import org.apache.shardingsphere.driver.api.yaml.YamlShardingSphereDataSourceFactory;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;
import org.springframework.context.annotation.Primary;
import org.springframework.core.env.Environment;
import org.springframework.core.io.ClassPathResource;
import org.springframework.util.PropertyPlaceholderHelper;
import org.springframework.util.StreamUtils;
import org.springframework.util.StringUtils;

import javax.sql.DataSource;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.sql.SQLException;

/**
 * 手动配置 ShardingSphere 数据源。
 * 凭证优先级：{@code IM_JDBC_*} 环境变量/系统属性 &gt; Nacos/Spring {@code spring.datasource.druid.*}
 * （及 {@code spring.datasource.*} 兜底）&gt; YAML 默认值。
 * 避免明文密码进仓库；IDEA 本地可直接复用 Nacos {@code datasource.yaml}。
 */
@Configuration
public class ShardingDataSourceConfig {

    private static final Logger log = LoggerFactory.getLogger(ShardingDataSourceConfig.class);

    private static final PropertyPlaceholderHelper PLACEHOLDER =
            new PropertyPlaceholderHelper("${", "}", ":", true);

    private final Environment environment;

    public ShardingDataSourceConfig(Environment environment) {
        this.environment = environment;
    }

    @Bean
    @Primary
    public DataSource dataSource() throws SQLException, IOException {
        String raw = StreamUtils.copyToString(
                new ClassPathResource("sharding-config.yml").getInputStream(), StandardCharsets.UTF_8);
        String resolved = PLACEHOLDER.replacePlaceholders(raw, this::resolvePlaceholder);

        String password = resolveJdbcPassword();
        if (!StringUtils.hasText(password)) {
            throw new IllegalStateException(
                    "MySQL password missing for ShardingSphere dataSource. "
                            + "Configure spring.datasource.druid.password in Nacos datasource.yaml, "
                            + "or set env/system property IM_JDBC_PASSWORD.");
        }

        String source = passwordSource();
        log.info("ShardingSphere JDBC credentials resolved (password from {})", source);

        return YamlShardingSphereDataSourceFactory.createDataSource(resolved.getBytes(StandardCharsets.UTF_8));
    }

    private String resolvePlaceholder(String name) {
        String override = firstNonBlank(System.getenv(name), System.getProperty(name));
        if (override != null) {
            return override;
        }
        return switch (name) {
            case "IM_JDBC_URL" -> firstNonBlank(
                    environment.getProperty("spring.datasource.druid.url"),
                    environment.getProperty("spring.datasource.url"));
            case "IM_JDBC_USERNAME" -> firstNonBlank(
                    environment.getProperty("spring.datasource.druid.username"),
                    environment.getProperty("spring.datasource.username"));
            case "IM_JDBC_PASSWORD" -> resolveJdbcPassword();
            default -> environment.getProperty(name);
        };
    }

    private String resolveJdbcPassword() {
        return firstNonBlank(
                System.getenv("IM_JDBC_PASSWORD"),
                System.getProperty("IM_JDBC_PASSWORD"),
                environment.getProperty("spring.datasource.druid.password"),
                environment.getProperty("spring.datasource.password"));
    }

    private String passwordSource() {
        if (StringUtils.hasText(System.getenv("IM_JDBC_PASSWORD"))
                || StringUtils.hasText(System.getProperty("IM_JDBC_PASSWORD"))) {
            return "IM_JDBC_PASSWORD";
        }
        if (StringUtils.hasText(environment.getProperty("spring.datasource.druid.password"))) {
            return "spring.datasource.druid.password";
        }
        if (StringUtils.hasText(environment.getProperty("spring.datasource.password"))) {
            return "spring.datasource.password";
        }
        return "none";
    }

    private static String firstNonBlank(String... values) {
        if (values == null) {
            return null;
        }
        for (String value : values) {
            if (StringUtils.hasText(value)) {
                return value;
            }
        }
        return null;
    }
}
