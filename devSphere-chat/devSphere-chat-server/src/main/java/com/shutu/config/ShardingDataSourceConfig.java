package com.shutu.config;

import org.apache.shardingsphere.driver.api.yaml.YamlShardingSphereDataSourceFactory;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;
import org.springframework.context.annotation.Primary;
import org.springframework.util.ResourceUtils;

import javax.sql.DataSource;
import java.io.File;
import java.io.IOException;
import java.sql.SQLException;

/**
 * 手动配置 ShardingSphere 数据源，确保在 Spring Boot 3 中能够正确加载和生效。
 */
@Configuration
public class ShardingDataSourceConfig {

    @Bean
    @Primary
    public DataSource dataSource() throws SQLException, IOException {
        // 加载 classpath 下的分片配置文件
        File file = ResourceUtils.getFile("classpath:sharding-config.yml");
        return YamlShardingSphereDataSourceFactory.createDataSource(file);
    }
}
