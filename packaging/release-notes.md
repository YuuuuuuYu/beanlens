초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.4.0에서 달라진 것**

- **IDE 설정 가져오기**: IntelliJ나 Eclipse로 연 적이 있는 프로젝트면 자바, 실행 구성, Gradle·Maven 설정, 인코딩, 단축키를 보여 주고 고른 것만 적용합니다.
- **자바를 못 찾던 경우를 고쳤습니다.** Eclipse에 등록된 JRE, `C:\dev`나 `D:\`처럼 직접 풀어 둔 JDK, 변수나 다른 파일에 적힌 자바 버전까지 찾습니다. 무엇을 왜 골랐는지 아래쪽 줄에 나옵니다.
- **git**: 커밋·파일·폴더·메서드의 히스토리, 커밋과 브랜치 비교(나란히 보기), 줄마다 마지막 커밋, 골라서 커밋, 올리기와 받기, 브랜치 전환, stash
- 파일 탭의 폴더를 깊이의 홀짝에 따라 다른 색으로 보여줍니다.
- EUC-KR(MS949) 소스를 읽고, 고쳐도 같은 인코딩으로 저장합니다.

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

**New in 0.4.0**

- **Imports IDE settings**: if the project was used in IntelliJ or Eclipse, it lists the Java, run configurations, Gradle and Maven settings, encoding and shortcuts found there, and applies only what you pick.
- **Finds Java where it was missed before**: JREs registered in Eclipse, JDKs unpacked into folders such as `C:\dev` or `D:\`, and versions written as variables or in other files. The bottom line shows which one is used and why.
- **Git**: history of commits, files, folders and methods, comparing commits and branches (side by side), the last commit of each line, committing selected files, push and pull, switching branches, stash.
- Folders in the Files tab alternate colors by depth.
- Reads EUC-KR (MS949) sources and saves them back in the same encoding.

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
