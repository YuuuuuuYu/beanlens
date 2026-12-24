package com.shop.order;

import static com.shop.order.QOrder.order;

import com.querydsl.jpa.impl.JPAQueryFactory;
import lombok.RequiredArgsConstructor;

@RequiredArgsConstructor
public class OrderRepositoryCustomImpl implements OrderRepositoryCustom {
    private final JPAQueryFactory queryFactory;

    @Override
    public Order search(String keyword) {
        return queryFactory.selectFrom(order)
            .leftJoin(QOrderItem.orderItem).fetchJoin()
            .where(order.status.eq(keyword))
            .fetchOne();
    }
}
