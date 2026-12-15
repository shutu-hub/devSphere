package com.shutu;

import com.shutu.feign.AvatarStorageFeignClient;
import org.mybatis.spring.annotation.MapperScan;
import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;
import org.springframework.cloud.openfeign.EnableFeignClients;

@MapperScan(value = "com.shutu.dao")
@EnableFeignClients(clients = AvatarStorageFeignClient.class)
@SpringBootApplication(scanBasePackages  = {"com.shutu","com.anji"})
public class AuthApplication {

    public static void main(String[] args) {
        SpringApplication.run(AuthApplication.class, args);
    }

}















