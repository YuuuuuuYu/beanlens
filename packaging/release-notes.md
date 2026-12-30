초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.9.0에서 달라진 것**

- **톰캣이 빨리 뜹니다.** war로 묶거나 복사하지 않고, 컴파일한 폴더와 jar를 톰캣에 그대로 붙입니다.
- **떠 있는 채로 고친 것을 반영합니다.** 업데이트 단추(ctrl-F10)로 화면·설정 파일, 클래스(디버그 중 핫 스왑), 재배포, 재시작 가운데 골라 합니다. 창을 벗어날 때 저절로 할 수도 있습니다.
- **톰캣 설정이 늘었습니다.** JDK, JMX 포트, 환경 변수, 펼친 채/war 파일, 실행 전 빌드와 작업, 브라우저 열기.
- **터미널 셸을 고를 수 있습니다.** 컴퓨터에 있는 셸을 찾아 보여줍니다. **Windows의 기본이 명령 프롬프트에서 Windows Terminal의 기본 프로필(없으면 PowerShell)로 바뀌었습니다.** 예전처럼 쓰려면 설정 → 터미널 셸에서 명령 프롬프트를 고릅니다.
- 셸만 연 터미널의 탭에서 멈추기 단추를 없앴습니다.
- Windows의 `.msi` 배포를 그만두었습니다.

**설치**

**Windows** (PowerShell)

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

설치하지 않고 쓰려면 아래에서 `.zip`을 받아 풀고 `beanlens-app.exe`를 실행합니다. `.msi`로 설치한 것은 위의 스크립트가 바꿔 놓습니다.

**Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

Linux는 64비트 x86, glibc 2.35 이상(Ubuntu 22.04부터)과 Vulkan 드라이버가 필요합니다.

**알아 둘 것**

- 서명하지 않은 빌드라 처음 실행할 때 "Windows의 PC 보호" 경고가 나올 수 있습니다. **추가 정보 → 실행**을 누릅니다. 경고 없이 설치하는 방법은 [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.ko.md#windows)에 있습니다.
- `git`이 설치되어 있어야 합니다. API 호출에는 `curl`이 필요합니다.
- Windows는 실제 화면에서 실행과 디버그를 확인했습니다.
- 프로젝트를 실행하고 디버깅하려면 JDK가 있어야 합니다. 식 평가와 조건부 중단점, Spring Boot의 핫 스왑, 톰캣이 아닌 WAS 실행은 아직 없습니다.

---

Early preview. Review Spring (Java/Kotlin) changes as API → service → repository → table flows instead of file lists, and run and debug with your IntelliJ or Eclipse run configurations.

**New in 0.9.0**

- **Tomcat starts faster.** No war is packaged or copied; the compiled folders and jars are mounted into Tomcat as they are.
- **Apply changes while it runs.** The Update button (ctrl-F10) updates resources, swaps classes (hot swap while debugging), redeploys or restarts. It can also happen when you leave the window.
- **More Tomcat settings**: JDK, JMX port, environment variables, exploded or war file, build and tasks before launch, opening a browser.
- **Pick the terminal shell** from the ones found on the computer. **On Windows the default changes from Command Prompt to the default profile of Windows Terminal (PowerShell without it).** Pick Command Prompt under settings → Terminal shell to keep the old behaviour.
- A plain terminal tab no longer has a stop button.
- The Windows `.msi` is no longer published.

**Install**

**Windows** (PowerShell)

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

To use beanlens without installing, download the `.zip` below, unpack it and run `beanlens-app.exe`. The script replaces an earlier `.msi` installation.

**Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

Linux needs 64-bit x86, glibc 2.35 or newer (Ubuntu 22.04 and later) and a Vulkan driver.

**Good to know**

- These builds are unsigned, so "Windows protected your PC" may appear the first time. Choose **More info → Run anyway**. The [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.md#windows) has a way to install without it.
- Requires `git`. API calls need `curl`.
- Running and debugging were checked in the real UI on Windows.
- Running and debugging a project needs a JDK. No expression evaluation, conditional breakpoints, hot swap for Spring Boot or servers other than Tomcat yet.
