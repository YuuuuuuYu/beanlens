package com.shop.order;

public record OrderResponse(Long id, String status) {
    static OrderResponse of(Order order) {
        return new OrderResponse(order.getId(), order.getStatus());
    }
}
