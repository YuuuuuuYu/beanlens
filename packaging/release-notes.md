초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.2.0에서 새로 된 것**

- 코드 정리: 바뀐 줄의 들여쓰기와 import 순서를 프로젝트 설정에 맞춥니다. 빌드의 Spotless, ktlint도 실행합니다. 명령줄은 `beanlens tidy`.
- IntelliJ·Eclipse에서 직접 바꾼 단축키 가져오기
- API 호출 (선택 기능, 설정 → 추가 기능에서 켜기)
- 단추의 설명에 단축키가 나오고, 설정 메뉴를 종류별로 묶었습니다.

**알아 둘 것**

- 서명·공증하지 않은 빌드입니다. 처음 실행할 때 경고를 넘기는 방법은 [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.ko.md#설치)를 보세요.
- `git`이 설치되어 있어야 합니다. API 호출에는 `curl`이 필요합니다.
- macOS와 Windows는 자동 빌드에서 실행되는지만 확인했고, 화면 조작은 확인하지 못했습니다.
- 프로젝트를 실행하고 디버깅하려면 JDK가 있어야 합니다. 식 평가와 조건부 중단점, Tomcat 실행 구성은 아직 없습니다.

---

Early preview. Review Spring (Java/Kotlin) changes as API → service → repository → table flows instead of file lists, and run and debug with your IntelliJ or Eclipse run configurations.

**New in 0.2.0**

- Tidy: brings changed lines in line with the project's indentation and import order, or runs the build's Spotless or ktlint. `beanlens tidy` on the command line.
- Import the shortcuts you changed in IntelliJ or Eclipse.
- API calls (optional, settings → Extras).
- Button tooltips show their shortcuts, and the settings menu is grouped.

**Good to know**

- Unsigned, not notarized. See the [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.md#install) for the first-launch warning.
- Requires `git`. API calls need `curl`.
- On macOS and Windows only the automated build and launch were checked, not the UI.
- Running and debugging a project needs a JDK. No expression evaluation, conditional breakpoints or Tomcat configurations yet.
