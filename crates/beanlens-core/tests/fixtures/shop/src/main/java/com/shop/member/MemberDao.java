package com.shop.member;

import org.mybatis.spring.SqlSessionTemplate;
import org.springframework.stereotype.Repository;

@Repository
public class MemberDao {
    private static final String NS = "member.";
    private final SqlSessionTemplate sqlSession;

    public MemberDao(SqlSessionTemplate sqlSession) {
        this.sqlSession = sqlSession;
    }

    public void lock(Long id) {
        sqlSession.selectOne(NS + "lock", id);
    }
}
