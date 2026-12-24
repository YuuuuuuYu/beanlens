package com.shop.order;

import org.springframework.stereotype.Component;

@Component
public class MailNotifier implements Notifier {
    @Override
    public void send(String message) {
        System.out.println("mail " + message);
    }
}
