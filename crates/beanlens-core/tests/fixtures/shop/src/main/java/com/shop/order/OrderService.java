package com.shop.order;

import org.springframework.transaction.annotation.Transactional;

public interface OrderService {
    @Transactional
    Order create(OrderRequest request);

    Order get(Long id);

    void cancel(Long id);
}
