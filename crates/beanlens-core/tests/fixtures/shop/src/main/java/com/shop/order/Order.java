package com.shop.order;

import jakarta.persistence.*;

@Entity
@Table(name = "orders")
public class Order {
    @Id
    private Long id;

    @Column(length = 20)
    private String status;

    private int count;

    public Long getId() {
        return id;
    }

    public String getStatus() {
        return status;
    }
}
