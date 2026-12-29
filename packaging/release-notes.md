초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.6.0에서 달라진 것**

- **IDE의 실행 설정 가운데 빠지던 것을 고쳤습니다.** 환경 변수 등에 적힌 `$PROJECT_DIR$` 같은 경로 변수를 풀지 않던 것과, IntelliJ의 "Override configuration properties"를 읽지 못하던 것입니다. `.env` 파일과 직접 등록한 경로 변수도 읽습니다. 옮기지 못한 설정은 터미널 첫머리에 알립니다.
- **터미널을 드래그하면 바로 복사됩니다.** 고른 글이 있으면 Ctrl+C도 복사합니다.
- **톰캣에서 실행하고 디버깅**: war 프로젝트를 설치된 톰캣에 올립니다. IntelliJ와 Eclipse의 설정에서 시작해 톰캣 폴더, 포트, 주소, VM 옵션을 바꿀 수 있습니다. Spring Boot 프로젝트에는 나오지 않습니다.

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
- 프로젝트를 실행하고 디버깅하려면 JDK가 있어야 합니다. 식 평가와 조건부 중단점, 톰캣이 아닌 WAS 실행은 아직 없습니다.

---

Early preview. Review Spring (Java/Kotlin) changes as API → service → repository → table flows instead of file lists, and run and debug with your IntelliJ or Eclipse run configurations.

**New in 0.6.0**

- **Fixed run settings from the IDE that were not applied.** Path variables such as `$PROJECT_DIR$` were left as they are in environment variables and a few other places, and IntelliJ's "Override configuration properties" were not read. `.env` files and your own path variables are read too. Settings that could not be carried over are listed at the top of the terminal.
- **Dragging over the terminal copies.** With something selected, Ctrl+C copies as well.
- **Run and debug on Tomcat**: WAR projects are deployed to an installed Tomcat. It starts from your IntelliJ or Eclipse settings, and the folder, port, context path and VM options can be changed. Spring Boot projects never see it.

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
- Running and debugging a project needs a JDK. No expression evaluation, conditional breakpoints or servers other than Tomcat yet.
