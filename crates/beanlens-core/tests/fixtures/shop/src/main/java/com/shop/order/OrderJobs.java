package com.shop.order;

import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.scheduling.annotation.Scheduled;
import org.springframework.stereotype.Component;

@Component
public class OrderJobs {
    private final OrderHistoryMapper historyMapper;

    public OrderJobs(OrderHistoryMapper historyMapper) {
        this.historyMapper = historyMapper;
    }

    @Scheduled(cron = "0 0 3 * * *")
    public void nightly() {
        historyMapper.count(1L);
    }

    @KafkaListener(topics = "order-paid")
    public void paid(String message) {
        historyMapper.updateStatus(1L, "PAID");
    }
}
