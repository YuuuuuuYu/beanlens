<img src="packaging/icon/beanlens.svg" width="96" align="right" alt="">

# beanlens

[English](README.md)

AI가 고친 Spring 코드를 **파일이 아니라 Spring 단위로** 확인하는 가벼운 도구입니다.

바뀐 파일 목록 대신, 어떤 API가 어떤 서비스와 저장소를 거쳐 어떤 테이블에 닿는지, 그중 어디가 바뀌었는지를 보여줍니다.

![beanlens 화면](docs/images/flow.png)

> 초기 버전입니다. 지금 되는 것과 아직 안 되는 것을 아래에 적었습니다.

## 할 수 있는 것

- **변경 리뷰**: 마지막 커밋이나 브랜치와 비교해 바뀐 API, 트랜잭션, 쿼리, 엔티티, 설정을 흐름과 함께 보여줍니다. 폴더별로도, API별로도 볼 수 있습니다. 바뀐 파일은 분류하지 못해도 빠짐없이 목록에 나옵니다.
- **JPA와 MyBatis를 한 흐름으로**: Spring Data, `@Query`, QueryDSL, MyBatis XML·애너테이션·문자열 호출, 이전 iBATIS, JdbcTemplate을 함께 잇습니다.
- **확인할 곳**: 읽기 전용 트랜잭션 안의 쓰기, 같은 클래스 안에서 불러 적용되지 않는 `@Transactional`, `${}` 치환, WHERE 없는 수정·삭제 등을 알려줍니다.
- **Java와 Kotlin**, Gradle과 Maven, 멀티 모듈. 프로젝트를 빌드하거나 실행하지 않고 읽습니다.
- **디버깅**: 소스에 중단점을 걸고 한 줄씩 실행합니다. 스택은 컨트롤러 → 서비스 → 저장소만 보이고 프록시와 라이브러리는 접힙니다. 변수를 볼 때 메서드를 부르지 않아서 지연 로딩이 일어나지 않습니다.
- **실행 구성 가져오기**: IntelliJ(`.idea`, `.run`)와 Eclipse(`.launch`, 작업 공간)의 Spring Boot, Application, Gradle, Maven, JUnit, Remote 구성을 읽습니다. 설정이 없으면 `@SpringBootApplication`을 찾아 바로 실행합니다.
- **톰캣**: war 프로젝트를 설치된 톰캣에 올려 실행하고 디버깅합니다. war로 묶지 않고 올려 빨리 뜨고, 떠 있는 채로 화면 파일과 클래스를 바꿉니다. IntelliJ, Smart Tomcat, Eclipse 서버의 설정을 그대로 씁니다. Spring Boot 프로젝트에는 나오지 않습니다.
- **IDE 설정 가져오기**: IntelliJ나 Eclipse로 연 적이 있는 프로젝트면 그때의 자바, 실행 구성, Gradle·Maven 설정, 인코딩, 단축키를 보여 주고 고른 것만 적용합니다.
- **git**: 커밋·파일·폴더·메서드의 히스토리, 커밋과 브랜치 비교, 줄마다 마지막 커밋, 골라서 커밋, 올리기와 받기, 브랜치 전환, 치워 두기(stash)
- **JDK 저절로 고르기**: IntelliJ와 Eclipse에 등록된 것, 드라이브에 풀어 둔 것까지 찾아 프로젝트의 자바 버전과 Gradle 버전에 맞는 것으로 실행합니다. `JAVA_HOME`을 잡지 않아도 됩니다.
- **실패한 까닭**: 실행이 실패하면 출력에서 까닭을 찾아 알려 주고, 컴파일 오류면 그 줄로 바로 갑니다.
- **서식 맞추기**: 에이전트가 고친 줄이 프로젝트의 들여쓰기나 import 순서(`.editorconfig`, IntelliJ, Eclipse 설정)와 다를 때만 단추가 나옵니다. 누르면 그 줄만 맞춥니다. 빌드에 Spotless나 ktlint가 있으면 그것을 실행할 수도 있습니다.
- **자동 저장**: IntelliJ처럼 손을 멈추거나, 다른 파일이나 창으로 옮기거나, 실행할 때 저장합니다. 그 사이 에이전트가 고친 파일은 덮어쓰지 않고 묻습니다.
- **터미널 셸**: 이 컴퓨터의 셸을 찾아 고를 수 있습니다. Windows에서는 Windows Terminal의 기본 프로필을 따릅니다.
- **로그 보기**: 터미널을 우클릭해 지우기, 찾기, 파일로 저장, 다시 실행을 하고, 스택 트레이스의 줄에서 소스로 바로 갑니다. 한글이 깨지지 않게 애플리케이션과 빌드 도구, 콘솔의 인코딩을 맞춥니다.
- **우클릭 메뉴**: 목록의 줄에서 변경 비교, 테스트 실행, 중단점, 요청 보내기, SQL 복사, 변경 되돌리기, 에이전트에 위치 넣기를 바로 합니다.
- **쓰던 단축키 그대로**: IntelliJ나 Eclipse에서 직접 바꾼 단축키를 설정 메뉴에서 가져옵니다.
- **API 호출** (선택 기능): API를 골라 코드에서 만든 요청을 보내고 응답을 봅니다. 설정의 추가 기능에서 켭니다.
- **명령과 에이전트 실행**: 한 칸에서 `./gradlew test`든 `claude`든 바로 시작합니다. 터미널에서 띄운 에이전트도 알아봅니다. 작업이 끝나면 떨어져 나간 데몬까지 정리합니다. 메모리 예산을 정해 두면, 작업들이 그보다 많이 쓰고 있을 때 시작하기 전에 묻습니다.
- **미리보기**: 마크다운과 SVG는 코드와 나란히 보고, PNG·JPEG·GIF·WebP 같은 그림은 확대해 봅니다. 그 밖의 파일은 기본 프로그램으로 엽니다.
- **패널 옮기기**: 목록, 실행, 디버그 패널을 왼쪽, 오른쪽, 위, 아래 원하는 곳에 둡니다. 소스만, 명령만, 모두 보기도 단축키로 바꿉니다.

## 아직 안 되는 것

- 식 평가, 조건부 중단점
- Spring Boot와 main 클래스 실행의 핫 스왑. 톰캣에 올린 애플리케이션은 메서드 본문을 바꿀 수 있습니다.
- Tomcat이 아닌 서버(Jetty, WildFly, WebLogic) 실행. 떠 있는 서버에 디버거를 연결할 수는 있습니다.
- IntelliJ/Eclipse 포맷터의 모든 규칙. 줄을 나누거나 합치지 않고 들여쓰기와 import 순서만 맞춥니다.
- API 호출에서 파일 보내기
- 자동 완성과 타입 검사: 소스는 읽고 가볍게 고치는 용도입니다.
- '변경' 탭에서는 이름을 바꾼 파일이 삭제와 추가로 나옵니다. 히스토리와 커밋 비교에서는 이름이 바뀐 것으로 나옵니다.
- git 충돌을 화면에서 푸는 기능. 터미널이나 에이전트로 풀어야 합니다.
- WebFlux 함수형 라우터(`router { … }`)는 API로 잡지 못합니다.

정적 분석이라 리플렉션, `getBean`, 런타임에 만들어지는 SQL은 알 수 없습니다. 확정하지 못한 연결에는 `?`가 붙습니다.

## 설치

`git`이 설치되어 있어야 합니다. Windows와 Linux를 지원합니다.

### Windows

[Releases](https://github.com/YuuuuuuYu/beanlens/releases)에서 받습니다.

PowerShell에서 이 한 줄을 실행합니다. 지금 사용자에게 설치하고 시작 메뉴에 등록하며, 관리자 권한은 필요 없습니다. [스크립트](install.ps1)가 릴리스의 SHA-256 값과 받은 파일을 견주고, 다르면 설치하지 않습니다.

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

갱신할 때는 다시 실행하면 되고, 설정은 그대로 남습니다. 지울 때는 설정 → 앱에서 지웁니다. 예전에 `.msi`로 설치한 것은 이 스크립트가 바꿔 놓습니다.

설치하지 않고 쓰려면 `…-windows-x64.zip`을 받아 압축을 풀고 `beanlens-app.exe`를 실행합니다.

아직 **서명하지 않은** 초기 시험판이라, zip으로 받으면 처음 실행할 때 "Windows의 PC 보호" 경고가 나올 수 있습니다. **추가 정보 → 실행**을 누르거나, 풀기 전에 받은 파일을 우클릭 → 속성 → **차단 해제**를 켜면 됩니다. 한 줄 설치에서는 이 경고가 나오지 않습니다. 경고는 **브라우저로 받은** 파일에 붙는 표시 때문입니다. 서명 계획은 [배포와 서명](docs/signing.md)에 적었습니다.

명령줄 도구 `beanlens.exe`도 함께 들어 있습니다. 설치하면 `%LOCALAPPDATA%\Programs\beanlens`에 있습니다.

### Linux

64비트 x86만 배포하고, **glibc 2.35 이상**이 필요합니다. Ubuntu 22.04, Debian 12, Fedora 36부터입니다. RHEL 9 계열(glibc 2.34)에서는 명령줄 도구만 실행되고 화면 프로그램은 실행되지 않습니다.

화면 프로그램에는 xcb, xkbcommon, Wayland, EGL과 **Vulkan 드라이버**가 필요합니다. 데스크톱으로 설치한 배포판에는 대부분 들어 있습니다. Ubuntu와 Debian에서는 이렇게 설치합니다.

```sh
sudo apt install git curl libxcb1 libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libwayland-egl1 libegl1 libvulkan1 mesa-vulkan-drivers
```

NVIDIA 전용 드라이버를 쓰면 Vulkan은 그 드라이버에 들어 있습니다. 그다음 이 한 줄로 설치합니다. 갱신할 때도 같습니다. [스크립트](install.sh)가 SHA-256 값을 확인합니다. 직접 받으려면 Releases의 `…-linux-x64.tar.gz`를 풀고 `./beanlens-app`을 실행합니다.

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

| 무엇 | 어디 |
|---|---|
| 프로그램 | `~/.local/opt/beanlens` |
| `beanlens`, `beanlens-app` 명령 | `~/.local/bin` |
| 앱 메뉴 항목 | `~/.local/share/applications/beanlens.desktop` |
| 설정 | `~/.config/beanlens` |

`beanlens` 명령을 찾지 못하면 `~/.profile`에 `export PATH="$HOME/.local/bin:$PATH"`를 넣고 다시 로그인합니다. 창이 뜨지 않으면 터미널에서 `beanlens-app`을 실행해 나오는 메시지를 확인합니다.

지울 때는 이렇게 합니다. 설정까지 지우려면 `~/.config/beanlens`도 지웁니다.

```sh
rm -rf ~/.local/opt/beanlens
rm -f ~/.local/bin/beanlens ~/.local/bin/beanlens-app
rm -f ~/.local/share/applications/beanlens.desktop ~/.local/share/icons/hicolor/256x256/apps/beanlens.png
```

화면은 Ubuntu의 가상 X11 화면에서 소프트웨어 렌더링으로 확인했고, 실제 GPU와 Wayland에서는 아직 확인하지 못했습니다.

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

| 키 | 동작 |
|---|---|
| ctrl-1 / 2 / 3 | 소스 / 명령 / 분할 |
| ctrl-k | 찾기 |
| ctrl-d | 코드와 변경 비교 바꾸기 |
| ctrl-s | 바로 저장. 보통은 저절로 저장됩니다. 설정에서 끌 수 있습니다 |
| ctrl-shift-t | 새 터미널 |
| ctrl-r | 다시 읽기 |

### 목록

![우클릭 메뉴](docs/images/menu.png)

왼쪽의 그림은 무엇인지(컨트롤러, 서비스, 저장소, 쿼리)를, 오른쪽 표시는 어떻게 바뀌었는지(추가, 변경, 삭제, 영향)를 나타냅니다. 그림의 이름은 설정(톱니바퀴) → **아이콘**에 있습니다.

![변경 탭의 폴더 보기](docs/images/split.png)

변경 탭은 **폴더별**과 **API별**로 볼 수 있습니다. 폴더별로 보면 파일 아래에 바뀐 메서드와 쿼리가 나오고, 화살표 뒤에 그것에 닿는 API가 나옵니다. API별로 보면 컨트롤러에서 테이블까지의 흐름에 바뀐 곳이 표시됩니다.

![파일 탭](docs/images/files.png)

폴더는 깊이가 홀수면 노란색, 짝수면 파란색이고, 같은 색의 세로선이 그 폴더의 끝까지 이어집니다. 빌드 결과(`build`, `target`, `node_modules` 등)와 `.git` 같은 숨은 폴더는 나오지 않습니다.

### 문서와 그림

![마크다운 미리보기](docs/images/preview.png)

마크다운과 SVG는 미리보기로 열리고, 오른쪽 위에서 **코드**, **코드와 미리보기**, **미리보기**를 고릅니다. 고른 것은 다음에도 그대로입니다. 고치는 대로 미리보기가 따라옵니다.

- 문서의 링크를 누르면 프로젝트의 파일은 여기서, 인터넷 주소는 브라우저에서 열립니다. `#제목`과 `Order.java#L20`도 됩니다.
- 문서 안의 그림은 프로젝트에 있는 것만 보여줍니다. 인터넷의 그림은 받지 않습니다.
- 그림은 ctrl을 누른 채 휠을 돌리거나 오른쪽 위의 단추로 키우고 줄입니다. 장면이 아주 많은 GIF는 메모리를 아끼려고 첫 장면만 보여줍니다.

### 패널 옮기기

![패널 옮기기](docs/images/panels.png)

목록, 실행, 디버그 패널의 머리에 있는 점 여섯 개(⠿)를 끌면 놓을 자리가 칠해집니다. 화면의 끝에 놓으면 그쪽 전체를, 다른 패널 위에 놓으면 그 패널의 옆이나 위아래를 차지합니다. 점을 누르면 메뉴에서 고를 수도 있습니다. 자리와 크기는 다음에 열어도 그대로이고, 설정 → **패널 배치**에서 기본 배치로 돌아갑니다.

### 처음 열 때: IDE 설정 가져오기

![가져오기 창](docs/images/import.png)

프로젝트에 `.idea`나 `.classpath`, `.settings`가 있거나 이 프로젝트를 가져온 Eclipse 작업 공간이 있으면 한 번 물어봅니다. 나중에 다시 하려면 설정(톱니바퀴) → **IDE 설정 가져오기**를 고릅니다. IDE의 파일은 읽기만 합니다.

| 가져오는 것 | IntelliJ | Eclipse |
|---|---|---|
| 자바 | 프로젝트 JDK, Gradle JVM | `.classpath`의 JRE, 작업 공간에 등록된 JRE |
| 실행 구성 | `.idea`, `.run` | `.launch`, 작업 공간 |
| Gradle | 설치 폴더, 사용자 폴더, 오프라인, VM 옵션 | Buildship 설정 |
| Maven | `settings.xml`, 저장소, 프로필, 오프라인 | m2e 설정 |
| 인코딩 | 프로젝트나 소스 폴더의 인코딩 | 〃 |
| 단축키 | 직접 바꾼 것까지 | 〃 |

EUC-KR(MS949)로 저장된 소스도 그대로 읽고, 고치면 같은 인코딩으로 저장합니다.

### 히스토리와 비교

![히스토리](docs/images/history.png)

왼쪽의 **히스토리** 탭에서 커밋을 누르면 바뀐 내용이 나옵니다. 위쪽의 브랜치 이름을 누르면 커밋, 올리기, 받기, 브랜치 전환을 할 수 있습니다.

| 하고 싶은 것 | 방법 |
|---|---|
| 파일, 폴더, 메서드의 히스토리 | 목록에서 우클릭 |
| 브랜치나 커밋을 지금 코드와 비교 | 브랜치 메뉴, 또는 커밋을 우클릭 |
| 커밋 두 개를 비교 | 하나를 우클릭해 **비교할 커밋으로 골라 두기**, 다른 하나를 우클릭해 비교 |
| 이 줄을 누가 왜 바꿨는지 | 줄에 커서를 두면 소스 아래에 나옵니다 |
| 전과 후를 좌우로 | 비교 화면의 **나란히 보기** |

커밋, 올리기, 받기는 터미널에서 그대로 실행하므로 훅의 출력과 로그인 물음이 보입니다. 강제로 올리거나(force push) 커밋을 지우는 단추는 없습니다.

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
| 바뀐 줄 서식 맞추기 | ctrl-alt-L | ctrl-shift-F |

터미널은 드래그하면 바로 복사됩니다. 화면 폭 때문에 접힌 줄은 한 줄로 이어집니다. 고른 글이 있을 때는 Ctrl+C도 복사이고, 없으면 실행 중인 프로그램에 보냅니다.

![터미널의 우클릭 메뉴](docs/images/terminal.png)

| 터미널에서 우클릭 | 단축키 | 하는 일 |
|---|---|---|
| `OrderService.java:6 보기` | | 스택 트레이스나 컴파일 오류의 줄에서 그 소스를 엽니다 |
| 찾기 | ctrl-shift-F | 최근 것부터 찾습니다. Enter는 위로, shift-Enter는 아래로 |
| 지우기 | ctrl-shift-K | 지나간 출력까지 모두 지웁니다. 실행 중인 프로그램은 그대로입니다 |
| 파일로 저장 | | 지금까지의 출력을 UTF-8 파일로 적습니다 |
| 에이전트에 넣기 | | 고른 로그를 돌고 있는 에이전트에 붙여 넣습니다 |
| 다시 실행 | | 떠 있으면 멈추고, 다 끝난 다음에 띄웁니다 |

#### 출력 인코딩

처음 값은 **자동**입니다. VM 옵션의 `-Dfile.encoding`, IDE에서 가져온 프로젝트 인코딩, UTF-8 순서로 정하고, 애플리케이션과 Gradle·Maven·톰캣, Windows의 콘솔에 같은 것을 알려 줍니다. 로그 설정에 다른 인코딩을 적어 두었다면 터미널의 우클릭 메뉴나 설정에서 고릅니다. 프로젝트마다 기억하고, 떠 있는 애플리케이션에는 다시 실행하면 적용됩니다.

UTF-8, EUC-KR(CP949), Windows-1252(ISO-8859-1), Windows-1251, Shift_JIS, GBK, Big5 가운데 고릅니다. 직접 연 터미널과 에이전트는 인코딩을 고르기 전까지 시스템의 설정을 그대로 씁니다.

작업 폴더는 IDE의 실행 구성에 적힌 것을 쓰고, 그 폴더가 없으면 모듈 폴더에서 실행하며 터미널 첫머리에 알립니다.

#### 터미널 셸

새 터미널과 아래 칸에 적은 명령은 여기서 고른 셸에서 돕니다. 설정 → **터미널 셸**에서 바꾸며, 목록에 없는 것은 파일로 고를 수 있습니다.

- **Windows**: PowerShell, Windows PowerShell, 명령 프롬프트, Git Bash, WSL 가운데 있는 것을 찾습니다. 고르지 않으면 Windows Terminal의 기본 프로필, 그것이 없으면 PowerShell을 씁니다. 0.8.0까지는 명령 프롬프트였습니다. `&`처럼 cmd 문법으로 적던 명령이 있다면 명령 프롬프트를 고릅니다.
- **Linux**: `SHELL`과 `/etc/shells`에서 찾고, 고르지 않으면 `SHELL`을 씁니다.

#### 톰캣에서 실행

war로 묶는 Gradle·Maven 모듈이 있고 그 모듈이 Spring Boot가 아니면, 실행 구성 옆에 **톰캣 설정** 단추가 나옵니다.

| 묶음 | 바꿀 수 있는 것 |
|---|---|
| 서버 | 톰캣 폴더, JDK, HTTP 포트, JMX 포트, VM 옵션, 환경 변수 |
| 배포 | 컨텍스트 경로, 펼친 채(war exploded) 또는 war 파일 |
| 실행 전 | 빌드할지, 그 전에 돌릴 Gradle 작업이나 Maven 골 |
| 실행 후 | 브라우저를 열지, 열 주소 |
| 떠 있는 동안 | **업데이트**를 눌렀을 때와 창을 벗어날 때 할 일 |

- IDE에 톰캣 구성이 있으면 그 값에서 시작하고, 여기서 바꾼 것만 따로 기억합니다. IDE의 파일은 바꾸지 않습니다.
- 톰캣은 IDE에 등록된 것, `CATALINA_HOME`, 흔히 두는 폴더에서 찾습니다. `javax`를 쓰면 9 이하, `jakarta`를 쓰면 10 이상을 고릅니다.
- 설치한 톰캣은 고치지 않습니다. `conf`를 복사해 포트와 애플리케이션을 넣고 그 폴더로 띄웁니다. 애플리케이션의 `META-INF/context.xml`과 톰캣의 `setenv`도 적용됩니다.
- 펼친 채로 올릴 때는 war를 만들거나 파일을 복사하지 않고, 컴파일한 폴더와 jar를 톰캣에 그대로 붙입니다. `war`에만 거는 설정(overlay, 파일 거르기 등)이 있거나 Tomcat 7이면 war를 만든 뒤에 올리고, 그 까닭을 터미널에 적습니다.
- JMX는 이 컴퓨터에서만 접속할 수 있습니다.
- 환경 변수는 **편집**을 눌러 뜨는 표에서 고칩니다. **붙여넣기**는 `.env` 여러 줄이나 `이름=값;이름=값` 한 줄을 넣고, 같은 이름은 값을 바꿉니다. IDE에 적힌 변수는 `IDE`로 표시하고 값을 가립니다. 값을 적으면 그 값으로 바꾸고, 비워 두면 IDE의 값을 씁니다. 표의 **확인** 뒤에 설정 창에서 저장해야 남습니다.
- 빌드 파일이 없는 Eclipse 프로젝트는 아직 올리지 못합니다.

떠 있는 동안 고친 것은 **업데이트** 단추(IntelliJ식 ctrl-F10)로 반영합니다. 옆의 화살표에서 그때그때 고를 수 있습니다.

| 하는 일 | 되는 것 |
|---|---|
| 화면·설정 파일만 | 리소스를 다시 만듭니다. 펼친 채로 올린 `webapp`의 파일은 저장만 해도 보입니다 |
| 클래스까지 | 컴파일해서, **디버그로 띄웠으면** 바뀐 클래스를 바꿔 끼웁니다. 메서드나 필드를 더하고 빼면 바꿀 수 없어 재배포를 권합니다 |
| 애플리케이션 재배포 | 다시 빌드하고 톰캣은 둔 채 애플리케이션만 다시 올립니다 |
| 서버 재시작 | 멈추고 다시 띄웁니다. 처음 값입니다 |

JDK는 IDE가 이 프로젝트에 쓰는 것, 빌드 파일에 적힌 버전, `JAVA_HOME` 순서로 고릅니다. 고른 버전은 아래쪽 줄에 나옵니다. 마우스를 올리면 까닭과 위치가 나오고, 눌러서 바꿀 수 있습니다.

실행은 프로젝트의 Gradle이나 Maven에 맡기고, 빌드 파일은 고치지 않습니다. 구성에 든 환경 변수의 값은 화면에 보여주지 않습니다.

### API 호출

![코드에서 만든 요청](docs/images/request.png)

목록의 API를 우클릭해 **요청 보내기**를 고르거나, 설정 → 추가 기능에서 켜면 소스 위에 **요청 보내기**가 나옵니다. 경로, 쿼리, 본문은 코드에서 만들고, 주소는 `application.yml`과 실행 구성에서 읽습니다. 컴퓨터에 있는 `curl`로 보내며, 누르기 전에는 아무것도 보내지 않습니다.

## 명령줄

```sh
beanlens review                      # 마지막 커밋 이후의 변경
beanlens review --base main          # main에서 갈라진 뒤의 변경
beanlens review --json               # 에이전트나 CI가 읽을 형식
beanlens flow 'POST /orders'         # API에서 테이블까지
beanlens table orders                # 이 테이블에 닿는 API
beanlens runs                        # 실행 구성과, 실행할 때 쓰는 명령
beanlens java                        # 쓰는 자바와 고른 까닭, 찾은 JDK, 가져올 수 있는 IDE 설정
beanlens tidy                        # 바뀐 줄이 프로젝트 서식에 맞는지 확인
beanlens tidy --write                # 맞게 고치기
```

## 문서

- [요구사항](docs/requirements.md)
- [설계](docs/design.md)
- [설계 검토와 검증 기록](docs/design-review.md)
- [배포와 서명](docs/signing.md)

## 라이선스

[Apache-2.0](LICENSE). Spring은 Broadcom Inc.의 상표이며, 이 프로젝트는 Broadcom과 관련이 없습니다.
