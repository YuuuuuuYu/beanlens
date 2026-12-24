package com.shop;

import java.math.BigDecimal;
import java.time.LocalDate;
import java.util.*;

public class Main {
    static final int STARTED = start();

    static int start() {
        return 7; // break:startup
    }

    public static void main(String[] args) throws Exception {
        OrderService service = OrderService.proxied();
        long total = service.place(new Order(1L, "keyboard", Status.PAID), 3); // break:call
        System.out.println("total " + total);
        List<String> names = Arrays.asList("b", "a");
        names.forEach(n -> service.log(n)); // break:lambda
        Runnable anonymous = new Runnable() {
            @Override
            public void run() {
                System.out.println("anonymous"); // break:anonymous
            }
        };
        anonymous.run();
        Thread[] ts = new Thread[4];
        for (int i = 0; i < ts.length; i++) {
            ts[i] = new Thread(new Worker(i), "worker-" + i);
            ts[i].start();
        }
        for (Thread t : ts) t.join();
        System.out.println("done " + Worker.count.get());
    }
}

class Worker implements Runnable {
    static final java.util.concurrent.atomic.AtomicInteger count = new java.util.concurrent.atomic.AtomicInteger();
    final int n;

    Worker(int n) {
        this.n = n;
    }

    @Override
    public void run() {
        count.incrementAndGet(); // break:worker
    }
}

enum Status {
    READY, PAID { @Override boolean closed() { return true; } };

    boolean closed() {
        return false;
    }
}

class Base {
    Long id;
}

class Order extends Base {
    final String name;
    final Status status;
    BigDecimal price = new BigDecimal("12900.50");
    LocalDate day = LocalDate.of(2026, 12, 24);
    String memo;

    Order(Long id, String name, Status status) {
        this.id = id;
        this.name = name;
        this.status = status;
    }

    @Override
    public String toString() {
        throw new IllegalStateException("디버거가 메서드를 불렀다");
    }
}
