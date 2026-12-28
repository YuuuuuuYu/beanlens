초기 시험판입니다. Spring(Java/Kotlin) 코드의 변경을 파일이 아니라 API → 서비스 → 저장소 → 테이블 흐름으로 보여주고, IntelliJ·Eclipse 실행 구성을 가져와 실행하고 디버깅합니다.

**0.3.0에서 달라진 것**

- **Windows에서 실행/디버그 단추가 마우스로 눌리지 않던 문제를 고쳤습니다.** 멈추기와 소스/명령/분할 단추도 같은 문제였습니다.
- IntelliJ가 받아 둔 JDK까지 찾아 프로젝트에 맞는 것으로 실행합니다. `JAVA_HOME`을 잡지 않아도 됩니다.
- 실행이 실패하면 까닭을 알려 주고, 컴파일 오류면 그 줄로 갑니다.
- 종류별 그림과 색, 상태 표시로 화면을 읽기 쉽게 바꿨습니다.
- 목록의 우클릭 메뉴, 자동 저장, 파일 하나만 되돌리기
- "차이"는 **변경 비교**로, "정리"는 맞출 줄이 있을 때만 나오는 **서식 맞추기**로 바꿨습니다.
- 로고와 한 줄 설치

**설치** (경고 창을 거치지 않습니다)

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

**알아 둘 것**

- 서명·공증하지 않은 빌드입니다. 아래 파일을 브라우저로 직접 받으면 처음 실행할 때 경고가 나옵니다. 넘기는 방법은 [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.ko.md#설치)를 보세요.
- `git`이 설치되어 있어야 합니다. API 호출에는 `curl`이 필요합니다.
- Windows는 실제 화면에서 실행과 디버그를 확인했습니다. macOS는 자동 빌드에서 실행되는지만 확인했습니다.
- 프로젝트를 실행하고 디버깅하려면 JDK가 있어야 합니다. 식 평가와 조건부 중단점, Tomcat 실행 구성은 아직 없습니다.

---

Early preview. Review Spring (Java/Kotlin) changes as API → service → repository → table flows instead of file lists, and run and debug with your IntelliJ or Eclipse run configurations.

**New in 0.3.0**

- **Fixed: on Windows, Run and Debug did not react to the mouse.** Stop and the layout buttons had the same problem.
- Finds the JDK that fits the project, including the ones IntelliJ downloaded. No `JAVA_HOME` needed.
- Says why a run failed, and jumps to the line of a compile error.
- Icons and colors by kind, and clear labels for what changed.
- Right-click menu, automatic saving, revert a single file.
- "Diff" is now **Compare**, and "Tidy" is now **Format**, shown only when there is something to fix.
- A logo, and a one-line install.

**Install** (without warning prompts)

```powershell
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
```

**Good to know**

- Unsigned, not notarized. See the [README](https://github.com/YuuuuuuYu/beanlens/blob/@TAG@/README.md#install) for the first-launch warning.
- Requires `git`. API calls need `curl`.
- Running and debugging were checked in the real UI on Windows. On macOS only the automated build and launch were checked.
- Running and debugging a project needs a JDK. No expression evaluation, conditional breakpoints or Tomcat configurations yet.
