초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.8.0에서 달라진 것**

- **로그의 한글이 깨지지 않습니다.** 애플리케이션, Gradle·Maven·톰캣, Windows의 콘솔이 저마다 다른 인코딩을 고르던 것을 하나로 맞춥니다. 설정이나 터미널의 우클릭 메뉴에서 UTF-8, EUC-KR(CP949) 등 일곱 가지 가운데 고를 수도 있습니다.
- **터미널에 우클릭 메뉴가 생겼습니다.** 지우기, 찾기, 모두 복사, 파일로 저장, 다시 실행, 고른 로그를 에이전트에 넣기를 합니다. 스택 트레이스의 줄에서는 그 소스를 바로 엽니다.
- **명령과 에이전트를 한 칸에서 시작합니다.** 동시에 실행할 수, 차례 기다리기, 시간과 메모리 상한은 없앴습니다. 대신 메모리 예산을 정해 두면, 작업들이 그보다 많이 쓰고 있을 때 시작하기 전에 한 번 묻습니다. 터미널에서 직접 띄운 `claude`, `codex` 같은 에이전트도 알아봅니다.
- **더 가볍고 덜 멈춥니다.** 저장한 뒤의 분석이 2~3배 빨라졌고, 테스트 코드가 많은 프로젝트는 읽은 내용의 메모리가 40% 줄었습니다. 바쁜 프로그램에 긴 글을 붙여넣거나 git이 느려도 화면이 굳지 않습니다.
- **만들어진 코드를 열다 꺼지던 문제를 고쳤습니다.** 수백 겹으로 겹친 호출이나 수천 개를 이어 붙인 문자열이 있으면 꺼질 수 있었습니다. 그래도 꺼지면 까닭을 남기고 다음에 열 때 알려 줍니다.
- **에이전트와 실행을 멈추면 바로 끝납니다.** Windows에서 자식 프로세스가 많으면 화면이 잠깐 굳던 것도 고쳤습니다. 종료를 미루는 프로그램은 한 번 더 누르면 바로 끝냅니다.

**설치**

**Windows**: 아래에서 `.msi`를 받아 실행하면 설치됩니다. 설치하지 않고 쓰려면 `.zip`을 받아 풀고 `beanlens-app.exe`를 실행합니다.

**Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

Linux는 64비트 x86, glibc 2.35 이상(Ubuntu 22.04부터)과 Vulkan 드라이버가 필요합니다.

**알아 둘 것**

- 서명하지 않은 빌드라 처음 실행할 때 "Windows의 PC 보호" 경고가 나올 수 있습니다. **추가 정보 → 실행**을 누릅니다. 경고 없이 설치하는 방법은 [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.ko.md#windows)에 있습니다.
- `git`이 설치되어 있어야 합니다. API 호출에는 `curl`이 필요합니다.
- Windows는 실제 화면에서 실행과 디버그를 확인했습니다.
- 프로젝트를 실행하고 디버깅하려면 JDK가 있어야 합니다. 식 평가와 조건부 중단점, 톰캣이 아닌 WAS 실행은 아직 없습니다.

---

Early preview. Review Spring (Java/Kotlin) changes as API → service → repository → table flows instead of file lists, and run and debug with your IntelliJ or Eclipse run configurations.

**New in 0.8.0**

- **Non-English logs stay readable.** The application, Gradle, Maven, Tomcat and the Windows console each picked their own encoding; now they are told the same one. You can also pick one of seven, such as UTF-8 or EUC-KR (CP949), in the settings or the terminal's right-click menu.
- **A right-click menu in the terminal**: clear, find, copy all, save to a file, run again, and insert the selected log into an agent. On a stack trace line it opens the source.
- **Commands and agents start from one box.** The limit on how many run at once, the queue, and the time and memory limits are gone. Set a memory budget instead, and beanlens asks before starting more once running jobs use that much. Agents such as `claude` or `codex` that you start inside a terminal are recognised too.
- **Lighter, with fewer freezes.** Analysis after a save is 2 to 3 times faster, and projects with many tests take 40% less memory for what was read. Pasting a long text into a busy program or a slow git no longer freezes the window.
- **No more crash on generated code.** Calls nested hundreds deep or thousands of joined strings could close the app. If it does crash, it now keeps the reason and tells you next time.
- **Agents and runs stop right away.** On Windows the window no longer freezes for a moment when there are many child processes. If a program puts off ending, press stop once more to end it at once.

**Install**

**Windows**: download the `.msi` below and run it. To use beanlens without installing, download the `.zip`, unpack it and run `beanlens-app.exe`.

**Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

Linux needs 64-bit x86, glibc 2.35 or newer (Ubuntu 22.04 and later) and a Vulkan driver.

**Good to know**

- These builds are unsigned, so "Windows protected your PC" may appear the first time. Choose **More info → Run anyway**. The [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.md#windows) has a way to install without it.
- Requires `git`. API calls need `curl`.
- Running and debugging were checked in the real UI on Windows.
- Running and debugging a project needs a JDK. No expression evaluation, conditional breakpoints or servers other than Tomcat yet.
