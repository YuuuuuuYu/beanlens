# beanlens

[English](README.md)

AI가 고친 Spring 코드를 **파일이 아니라 Spring 단위로** 확인하는 가벼운 도구입니다.

바뀐 파일 목록 대신, 어떤 API가 어떤 서비스와 저장소를 거쳐 어떤 테이블에 닿는지, 그중 어디가 바뀌었는지를 보여줍니다.

![beanlens 화면](docs/images/split.png)

> 초기 버전입니다. 지금 되는 것과 아직 안 되는 것을 아래에 적었습니다.

## 할 수 있는 것

- **변경 리뷰**: 마지막 커밋이나 브랜치와 비교해 바뀐 API, 트랜잭션, 쿼리, 엔티티, 설정을 흐름과 함께 보여줍니다. 바뀐 파일은 분류하지 못해도 빠짐없이 목록에 나옵니다.
- **JPA와 MyBatis를 한 흐름으로**: Spring Data, `@Query`, QueryDSL, MyBatis XML·애너테이션·문자열 호출, 이전 iBATIS, JdbcTemplate을 함께 잇습니다.
- **확인할 곳**: 읽기 전용 트랜잭션 안의 쓰기, 같은 클래스 안에서 불러 적용되지 않는 `@Transactional`, `${}` 치환, WHERE 없는 수정·삭제 등을 알려줍니다.
- **Java와 Kotlin**, Gradle과 Maven, 멀티 모듈. 프로젝트를 빌드하거나 실행하지 않고 읽습니다.
- **에이전트 실행**: 동시에 실행할 수를 정하면 나머지는 기다립니다. 작업이 끝나면 떨어져 나간 데몬까지 정리합니다.
- **세 가지 배치**: 소스, 명령, 분할

## 아직 안 되는 것

- 디버깅, IntelliJ/Eclipse 설정 가져오기: 다음 단계입니다. [요구사항](docs/requirements.md#4-단계) 참고.
- 자동 완성과 타입 검사: 소스는 읽고 가볍게 고치는 용도입니다.
- 이름을 바꾼 파일은 삭제와 추가로 나옵니다.
- WebFlux 함수형 라우터(`router { … }`)는 API로 잡지 못합니다.

정적 분석이라 리플렉션, `getBean`, 런타임에 만들어지는 SQL은 알 수 없습니다. 확정하지 못한 연결에는 `?`가 붙습니다.

## 설치

아직 배포 파일이 없어 직접 빌드합니다. 최신 안정판 [Rust](https://rustup.rs)와 `git`이 필요합니다.

```sh
git clone https://github.com/YuuuuuuYu/beanlens
cd beanlens
cargo build --release -p beanlens-cli   # 명령줄: target/release/beanlens
cargo build --release -p beanlens-app   # 화면: target/release/beanlens-app
```

Linux에서 화면을 빌드하려면 다음이 더 필요합니다.

```sh
sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libfontconfig-dev
```

## 화면

```sh
beanlens-app ~/work/my-spring-project
```

| 키 (macOS는 cmd) | 동작 |
|---|---|
| ctrl-1 / 2 / 3 | 소스 / 명령 / 분할 |
| ctrl-k | 찾기 |
| ctrl-d | 차이 보기 |
| ctrl-s | 저장. 그 사이 다른 곳에서 바뀐 파일은 덮어쓰지 않습니다 |
| ctrl-shift-t | 새 터미널 |
| ctrl-r | 다시 읽기 |

## 명령줄

```sh
beanlens review                      # 마지막 커밋 이후의 변경
beanlens review --base main          # main에서 갈라진 뒤의 변경
beanlens review --json               # 에이전트나 CI가 읽을 형식
beanlens flow 'POST /orders'         # API에서 테이블까지
beanlens table orders                # 이 테이블에 닿는 API
```

## 문서

- [요구사항](docs/requirements.md)
- [설계](docs/design.md)
- [설계 검토와 검증 기록](docs/design-review.md)

## 라이선스

[Apache-2.0](LICENSE). Spring은 Broadcom Inc.의 상표이며, 이 프로젝트는 Broadcom과 관련이 없습니다.
