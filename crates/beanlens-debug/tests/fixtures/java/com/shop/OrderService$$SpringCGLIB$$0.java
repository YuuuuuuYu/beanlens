package com.shop;

/** Spring이 만드는 프록시처럼 줄 번호 없이 컴파일한다. */
public class OrderService$$SpringCGLIB$$0 extends OrderService {
    final Interceptor CGLIB$CALLBACK_0;

    public OrderService$$SpringCGLIB$$0(OrderService target) {
        CGLIB$CALLBACK_0 = new Interceptor(target);
    }

    @Override
    public long place(Order order, int count) {
        return org.unknown.Transactions.run(() -> CGLIB$CALLBACK_0.advised.targetSource.target.place(order, count));
    }

    static class Interceptor {
        final Advised advised;

        Interceptor(OrderService t) {
            advised = new Advised(t);
        }
    }

    static class Advised {
        final TargetSource targetSource;

        Advised(OrderService t) {
            targetSource = new TargetSource(t);
        }
    }

    static class TargetSource {
        final OrderService target;

        TargetSource(OrderService t) {
            target = t;
        }
    }
}
