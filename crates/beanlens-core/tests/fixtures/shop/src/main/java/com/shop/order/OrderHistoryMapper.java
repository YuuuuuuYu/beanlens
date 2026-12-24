package com.shop.order;

import org.apache.ibatis.annotations.Mapper;
import org.apache.ibatis.annotations.Select;

@Mapper
public interface OrderHistoryMapper {
    void insertHistory(Long orderId, String status);

    void updateStatus(Long orderId, String status);

    @Select("select count(*) from order_history where order_id = #{orderId}")
    int count(Long orderId);
}
