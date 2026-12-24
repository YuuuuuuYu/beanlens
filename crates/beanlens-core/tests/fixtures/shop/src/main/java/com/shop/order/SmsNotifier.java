package com.shop.order;

import org.springframework.jdbc.core.JdbcTemplate;
import org.springframework.stereotype.Component;

@Component("sms")
public class SmsNotifier implements Notifier {
    private JdbcTemplate jdbcTemplate;

    @Override
    public void send(String message) {
        jdbcTemplate.update("insert into sms_outbox(message) values (?)", message);
    }
}
