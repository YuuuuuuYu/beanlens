package com.shop.order;

import com.shop.common.UseCase;
import com.shop.member.MemberDao;
import com.shop.coupon.CouponService;
import lombok.RequiredArgsConstructor;
import org.springframework.beans.factory.annotation.Qualifier;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.transaction.annotation.Transactional;

@UseCase
@RequiredArgsConstructor
@Transactional(readOnly = true)
public class OrderServiceImpl implements OrderService {
    private final OrderRepository orderRepository;
    private final OrderHistoryMapper historyMapper;
    private final MemberDao memberDao;
    private final CouponService couponService;
    private final Notifier mailNotifier;
    @Qualifier("sms")
    private final Notifier notifier;

    @Value("${order.max-count:5}")
    private int maxCount;

    @Override
    public Order create(OrderRequest request) {
        memberDao.lock(request.memberId());
        var saved = orderRepository.save(new Order());
        historyMapper.insertHistory(saved.getId(), "CREATED");
        couponService.use(request.memberId());
        notifier.send("created");
        return saved;
    }

    @Override
    public Order get(Long id) {
        orderRepository.search("x");
        return orderRepository.findWithItems(id);
    }

    @Override
    public void cancel(Long id) {
        changeStatus(id);
        mailNotifier.send("cancelled");
    }

    @Transactional
    public void changeStatus(Long id) {
        historyMapper.updateStatus(id, "CANCELLED");
    }
}
