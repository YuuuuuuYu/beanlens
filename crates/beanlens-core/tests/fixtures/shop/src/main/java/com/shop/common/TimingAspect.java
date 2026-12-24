package com.shop.common;

import org.aspectj.lang.ProceedingJoinPoint;
import org.aspectj.lang.annotation.Around;
import org.aspectj.lang.annotation.Aspect;
import org.springframework.stereotype.Component;

@Aspect
@Component
public class TimingAspect {
    @Around("execution(* com.shop..*Service.*(..))")
    public Object time(ProceedingJoinPoint point) throws Throwable {
        return point.proceed();
    }
}
