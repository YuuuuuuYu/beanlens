초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.5.0에서 달라진 것**

- **`java.exe`를 시작하지 못한다며 실행이 실패하던 것을 고쳤습니다.** IDE에 적힌 작업 폴더를 `file://`이나 상대 경로까지 알아듣고, 그 폴더가 없으면 모듈 폴더에서 실행합니다.
- 에이전트가 `gradlew`를 쓰고 끝날 때, 실행해 둔 애플리케이션까지 꺼질 수 있던 것을 고쳤습니다.
- Gradle이 숨기는 실패 까닭(없는 폴더, 보안 프로그램의 차단, 메모리 부족 등)을 찾아 보여줍니다.
- **패널 옮기기**: 목록, 실행, 디버그 패널 머리의 점 여섯 개를 끌어 왼쪽, 오른쪽, 위, 아래 어디로든 옮깁니다. 자리와 크기는 다음에 열어도 그대로입니다.
- **변경 탭을 폴더별로** 봅니다. 파일 아래에 바뀐 메서드와 쿼리, 그것에 닿는 API가 나옵니다. 이전처럼 API별로도 볼 수 있습니다.

**설치** (경고 창을 거치지 않습니다)

**Windows**

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

**macOS, Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

Linux는 64비트 x86, glibc 2.35 이상(Ubuntu 22.04부터)과 Vulkan 드라이버가 필요합니다.

**알아 둘 것**

- 서명·공증하지 않은 빌드입니다. 아래 파일을 브라우저로 직접 받으면 처음 실행할 때 경고가 나옵니다. zip을 풀기 전에 속성에서 **차단 해제**를 켜면 나오지 않습니다. 자세한 것은 [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.ko.md#설치)를 보세요.
- `git`이 설치되어 있어야 합니다. API 호출에는 `curl`이 필요합니다.
- Windows는 실제 화면에서 실행과 디버그를 확인했습니다. macOS는 자동 빌드에서 실행되는지만 확인했습니다.
- 프로젝트를 실행하고 디버깅하려면 JDK가 있어야 합니다. 식 평가와 조건부 중단점, Tomcat 실행 구성은 아직 없습니다.

---

Early preview. Review Spring (Java/Kotlin) changes as API → service → repository → table flows instead of file lists, and run and debug with your IntelliJ or Eclipse run configurations.

**New in 0.5.0**

- **Fixed runs failing because `java.exe` could not be started.** Working folders written as `file://` or relative paths in the IDE now work, and a missing one falls back to the module folder.
- Fixed a running application being stopped when an agent that had used `gradlew` finished.
- Shows the reason Gradle hides when Java does not start: a missing folder, security software, not enough memory.
- **Movable panels**: drag the six dots on the list, runs or debug panel to any side. Places and sizes are kept.
- **Changes by folder**: each changed file lists its changed methods and queries and the APIs that reach them. Grouping by API is still there.

**Install** (without warning prompts)

**Windows**

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

**macOS, Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
```

Linux needs 64-bit x86, glibc 2.35 or newer (Ubuntu 22.04 and later) and a Vulkan driver.

**Good to know**

- Unsigned, not notarized. See the [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.md#install) for the first-launch warning.
- Requires `git`. API calls need `curl`.
- Running and debugging were checked in the real UI on Windows. On macOS only the automated build and launch were checked.
- Running and debugging a project needs a JDK. No expression evaluation, conditional breakpoints or Tomcat configurations yet.
