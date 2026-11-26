package com.shutu.config;

import org.apache.shardingsphere.driver.api.yaml.YamlShardingSphereDataSourceFactory;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;
import org.springframework.context.annotation.Primary;
import org.springframework.core.io.ClassPathResource;
import org.springframework.util.StreamUtils;

import javax.sql.DataSource;
import java.io.IOException;
import java.sql.SQLException;

/**
 * 手动配置 ShardingSphere 数据源，确保在 Spring Boot 3 中能够正确加载和生效。
 * jar 包内无法用 ResourceUtils.getFile，改为按 classpath 字节流加载。
 */
@Configuration
public class ShardingDataSourceConfig {

    @Bean
    @Primary
    public DataSource dataSource() throws SQLException, IOException {
        byte[] yamlBytes = StreamUtils.copyToByteArray(new ClassPathResource("sharding-config.yml").getInputStream());
        return YamlShardingSphereDataSourceFactory.createDataSource(yamlBytes);
    }
}
