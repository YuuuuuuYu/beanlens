package com.shop;

import com.shop.order.OrderService;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;

@RestController
class OrderController {
    private final OrderService service;
    private final String greeting;

    OrderController(OrderService service, @Value("${shop.greeting:none}") String greeting) {
        this.service = service;
        this.greeting = greeting;
    }

    @PostMapping("/orders")
    String place(@RequestParam String product) {
        long id = service.place(product); // break:controller
        return greeting + " " + id; // break:after
    }
}
