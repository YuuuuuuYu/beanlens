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
- **디버깅**: 소스에 중단점을 걸고 한 줄씩 실행합니다. 스택은 컨트롤러 → 서비스 → 저장소만 보이고 프록시와 라이브러리는 접힙니다. 변수를 볼 때 메서드를 부르지 않아서 지연 로딩이 일어나지 않습니다.
- **실행 구성 가져오기**: IntelliJ(`.idea`, `.run`)와 Eclipse(`.launch`, 작업 공간)의 Spring Boot, Application, Gradle, Maven, JUnit, Remote 구성을 읽습니다. 설정이 없으면 `@SpringBootApplication`을 찾아 바로 실행합니다.
- **코드 정리**: 에이전트가 고친 줄만 프로젝트의 들여쓰기와 import 순서(`.editorconfig`, IntelliJ, Eclipse 설정)에 맞춥니다. 빌드에 Spotless나 ktlint가 있으면 그것을 실행합니다.
- **쓰던 단축키 그대로**: IntelliJ나 Eclipse에서 직접 바꾼 단축키를 설정 메뉴에서 가져옵니다.
- **API 호출** (선택 기능): API를 골라 코드에서 만든 요청을 보내고 응답을 봅니다. 설정의 추가 기능에서 켭니다.
- **에이전트 실행**: 동시에 실행할 수를 정하면 나머지는 기다립니다. 작업이 끝나면 떨어져 나간 데몬까지 정리합니다.
- **세 가지 배치**: 소스, 명령, 분할

## 아직 안 되는 것

- 식 평가, 조건부 중단점, 실행 중 코드 바꾸기(핫 스왑)
- Tomcat 같은 외부 서버 실행 구성. 떠 있는 서버에 디버거를 연결할 수는 있습니다.
- IntelliJ/Eclipse 포맷터의 모든 규칙. 줄을 나누거나 합치지 않고 들여쓰기와 import 순서만 맞춥니다.
- API 호출에서 파일 보내기
- 자동 완성과 타입 검사: 소스는 읽고 가볍게 고치는 용도입니다.
- 이름을 바꾼 파일은 삭제와 추가로 나옵니다.
- WebFlux 함수형 라우터(`router { … }`)는 API로 잡지 못합니다.

정적 분석이라 리플렉션, `getBean`, 런타임에 만들어지는 SQL은 알 수 없습니다. 확정하지 못한 연결에는 `?`가 붙습니다.

## 설치

[Releases](https://github.com/YuuuuuuYu/beanlens/releases)에서 운영체제에 맞는 파일을 받습니다. `git`이 설치되어 있어야 합니다. 지금은 **서명하지 않은** 초기 시험판입니다.

| 운영체제 | 파일 | 받은 뒤 |
|---|---|---|
| macOS (Apple 칩) | `…-macos-arm64.dmg` | beanlens를 응용 프로그램으로 끌어놓기 |
| macOS (Intel) | `…-macos-x64.dmg` | beanlens를 응용 프로그램으로 끌어놓기 |
| Windows | `…-windows-x64.zip` | 압축 풀고 `beanlens-app.exe` 실행 |
| Linux | `…-linux-x64.tar.gz` | 압축 풀고 `./beanlens-app` 실행 (Vulkan 드라이버 필요) |

macOS는 공증을 받지 않은 앱이라 처음 실행을 막습니다. 한 번 열어 본 뒤 시스템 설정 → 개인정보 보호 및 보안에서 **그래도 열기**를 누릅니다. Windows에서 SmartScreen 경고가 뜨면 **추가 정보 → 실행**을 누릅니다.

명령줄 도구 `beanlens`는 zip과 tar.gz에 함께 있고, macOS에서는 `beanlens.app/Contents/MacOS/beanlens`에 있습니다.

### 소스에서 빌드

최신 안정판 [Rust](https://rustup.rs)와 `git`이 필요합니다.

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

### 실행과 디버깅

![멈춘 화면](docs/images/debug.png)

위쪽에서 실행 구성을 고르고 **실행**이나 **디버그**를 누릅니다. 줄 번호 왼쪽을 누르면 중단점이 걸립니다. 단축키는 설정에서 IntelliJ식과 Eclipse식 중에 고르거나, 쓰던 IDE에서 가져옵니다.

| 동작 | IntelliJ식 | Eclipse식 |
|---|---|---|
| 디버그 / 실행 | shift-F9 / shift-F10 | F11 / ctrl-F11 |
| 중단점 | ctrl-F8 | ctrl-shift-b |
| 계속 | F9 | F8 |
| 한 줄 실행 | F8 | F6 |
| 안으로 / 밖으로 | F7 / shift-F8 | F5 / F7 |
| 바뀐 줄 정리 | ctrl-alt-L | ctrl-shift-F |

실행은 프로젝트의 Gradle이나 Maven에 맡기고, 빌드 파일은 고치지 않습니다. 구성에 든 환경 변수의 값은 화면에 보여주지 않습니다.

### API 호출

![중단점에 멈춘 채 응답을 기다리는 화면](docs/images/request.png)

설정 → 추가 기능에서 켜면 API 소스 위에 **호출**이 나옵니다. 경로, 쿼리, 본문은 코드에서 만들고, 주소는 `application.yml`과 실행 구성에서 읽습니다. 컴퓨터에 있는 `curl`로 보내며, 누르기 전에는 아무것도 보내지 않습니다.

## 명령줄

```sh
beanlens review                      # 마지막 커밋 이후의 변경
beanlens review --base main          # main에서 갈라진 뒤의 변경
beanlens review --json               # 에이전트나 CI가 읽을 형식
beanlens flow 'POST /orders'         # API에서 테이블까지
beanlens table orders                # 이 테이블에 닿는 API
beanlens runs                        # 실행 구성과, 실행할 때 쓰는 명령
beanlens tidy                        # 바뀐 줄이 프로젝트 서식에 맞는지 확인
beanlens tidy --write                # 맞게 고치기
```

## 문서

- [요구사항](docs/requirements.md)
- [설계](docs/design.md)
- [설계 검토와 검증 기록](docs/design-review.md)

## 라이선스

[Apache-2.0](LICENSE). Spring은 Broadcom Inc.의 상표이며, 이 프로젝트는 Broadcom과 관련이 없습니다.
