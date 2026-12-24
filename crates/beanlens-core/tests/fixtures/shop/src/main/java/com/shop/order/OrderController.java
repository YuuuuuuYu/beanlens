package com.shop.order;

import com.shop.common.Paths;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.*;

@RestController
@RequiredArgsConstructor
@RequestMapping(Paths.ORDERS)
public class OrderController implements OrderApi {
    private final OrderService orderService;

    @PostMapping
    public OrderResponse create(@RequestBody OrderRequest request) {
        return OrderResponse.of(orderService.create(request));
    }

    @GetMapping({"/{id}", "/by-id/{id}"})
    public OrderResponse get(@PathVariable Long id) {
        return OrderResponse.of(orderService.get(id));
    }

    @Override
    public void cancel(Long id) {
        orderService.cancel(id);
    }
}
