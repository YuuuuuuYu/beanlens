package com.shop.coupon

import jakarta.persistence.Entity
import jakarta.persistence.Id
import org.springframework.data.repository.CrudRepository

@Entity
class Coupon(@Id val id: Long, val memberId: Long)

interface CouponRepository : CrudRepository<Coupon, Long> {
    fun findByMemberId(memberId: Long): Coupon?
}
