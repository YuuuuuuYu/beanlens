package com.shop.order;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "orders")
public class Order {
    @Id
    @GeneratedValue
    Long id;
    String product;
    @ManyToOne(fetch = FetchType.LAZY)
    Member member;
    @ElementCollection
    List<String> tags = new ArrayList<>();

    protected Order() {}

    Order(Member member, String product) {
        this.member = member;
        this.product = product;
        tags.add("new");
    }
}
