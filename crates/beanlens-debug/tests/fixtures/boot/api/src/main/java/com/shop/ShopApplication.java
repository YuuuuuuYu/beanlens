package com.shop;

import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;

@SpringBootApplication
public class ShopApplication {
    public static void main(String[] args) {
        SpringApplication.run(ShopApplication.class, args); // break:start
        org.slf4j.LoggerFactory.getLogger(ShopApplication.class).info("주문 서버 준비");
    }
}
