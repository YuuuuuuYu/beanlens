package com.shop;

import java.util.*;

public class OrderService {
    private final Map<String, Integer> stock = new LinkedHashMap<>();

    static OrderService proxied() throws Exception {
        Class<?> c = Class.forName("com.shop.OrderService$$SpringCGLIB$$0");
        return (OrderService) c.getDeclaredConstructor(OrderService.class).newInstance(new OrderService());
    }

    public long place(Order order, int count) {
        List<Order> lines = new ArrayList<>(); // break:place
        for (int i = 0; i < count; i++) {
            lines.add(order);
        }
        stock.put(order.name, count);
        stock.put("mouse", null);
        String text = "주문 \"" + order.name + "\"\n";
        int[] numbers = {1, 2, 3};
        Set<String> tags = new HashSet<>(Collections.singletonList("new"));
        Map<Integer, String> many = new HashMap<>();
        for (int i = 0; i < 300; i++) many.put(i, "v" + i);
        long total = sum(lines); // break:sum
        return total; // break:return
    }

    private long sum(List<Order> lines) {
        long n = 0;
        for (Order o : lines) {
            n += o.id;
        }
        return n;
    }

    void log(String s) {
        System.out.println("log " + s);
    }
}
