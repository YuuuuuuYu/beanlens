package com.shop.order;

import jakarta.persistence.EntityManager;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

@Service
public class OrderService {
    private final OrderRepository orders;
    private final EntityManager em;

    public OrderService(OrderRepository orders, EntityManager em) {
        this.orders = orders;
        this.em = em;
    }

    @Transactional
    public long place(String product) {
        Member member = new Member(); // break:place
        em.persist(member);
        Order order = orders.save(new Order(member, product));
        em.flush();
        em.clear();
        Order found = orders.findById(order.id).orElseThrow();
        return found.id; // break:found
    }
}
