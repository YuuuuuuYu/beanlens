package com.shop.order;

import org.junit.jupiter.api.Assertions;
import org.junit.jupiter.api.Test;

class OrderTest {
    @Test
    void keepsTheProduct() {
        Order order = new Order(null, "mouse");
        Assertions.assertEquals("mouse", order.product); // break:test
    }

    @Test
    void other() {
        Assertions.fail("이 테스트는 고르지 않았다");
    }
}
