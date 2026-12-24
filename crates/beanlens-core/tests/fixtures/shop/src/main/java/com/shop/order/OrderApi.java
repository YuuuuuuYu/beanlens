package com.shop.order;

import org.springframework.web.bind.annotation.DeleteMapping;
import org.springframework.web.bind.annotation.PathVariable;

public interface OrderApi {
    @DeleteMapping("/{id}")
    void cancel(@PathVariable Long id);
}
