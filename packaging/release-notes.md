초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.7.0에서 달라진 것**

- **미리보기**: 마크다운과 SVG는 코드와 나란히 보고, PNG·JPEG·GIF·WebP 같은 그림은 확대해 봅니다. 문서의 링크를 누르면 프로젝트의 파일이 열립니다. 그 밖의 파일은 기본 프로그램으로 엽니다.
- **파일 탭에 모든 파일이 나옵니다.** 지금까지는 Java, XML, 설정 파일만 나왔습니다. 빌드 결과는 빠집니다.
- **패널의 설명 글을 없앴습니다.** 이름과 값, 상태만 남겨 자리가 넓어졌습니다. 쓰는 법은 README에 있습니다.
- **Windows 설치 파일(msi)이 생겼습니다.** 관리자 권한 없이 설치하고, 새 msi를 실행하면 갱신됩니다. 한 줄 명령으로 설치한 것도 이어받습니다. zip도 그대로 있습니다.
- **macOS용 배포를 그만둡니다.** Windows와 Linux에 집중합니다. 마지막 macOS 버전은 0.6.0입니다.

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

**New in 0.7.0**

- **Previews**: Markdown and SVG next to their source, and PNG, JPEG, GIF, WebP and other images with zoom. Links in documents open project files. Anything else opens in its default app.
- **The Files tab lists every file.** Until now it had only Java, XML and config files. Build output is left out.
- **Explanations are gone from the panels.** Only names, values and states remain, which leaves more room. How to use things is in the README.
- **A Windows installer (msi).** It needs no administrator rights, and running a newer one updates. It takes over from an install made with the one-line command. The zip is still there.
- **No more macOS builds.** beanlens now focuses on Windows and Linux. 0.6.0 is the last version for macOS.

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
