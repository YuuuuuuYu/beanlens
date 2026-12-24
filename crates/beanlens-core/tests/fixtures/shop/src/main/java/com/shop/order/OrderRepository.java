package com.shop.order;

import com.shop.common.BaseRepository;
import org.springframework.data.jpa.repository.Query;

public interface OrderRepository extends BaseRepository<Order>, OrderRepositoryCustom {
    Order findByStatus(String status);

    @Query("select o from Order o join fetch o.items join OrderItem i on i.id = o.id where o.id = :id")
    Order findWithItems(Long id);

    @Query(value = "select * from orders_archive", nativeQuery = true)
    Order findArchived();
}
