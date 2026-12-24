package org.unknown;

import java.util.concurrent.Callable;

/** 디버거가 이름을 모르는 라이브러리. 부르기 전과 후에 하는 일이 많다. */
public class Transactions {
    static int depth;

    public static <T> T run(Callable<T> body) {
        begin();
        try {
            for (int i = 0; i < 3; i++) {
                log("before " + i);
            }
            return body.call();
        } catch (Exception e) {
            throw new IllegalStateException(e);
        } finally {
            end();
        }
    }

    static void begin() {
        depth++;
        log("begin");
    }

    static void end() {
        log("commit");
        depth--;
    }

    static void log(String s) {
        depth += s.isEmpty() ? 1 : 0;
    }
}
