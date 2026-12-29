# 배포와 서명

기준: 2026년 12월

## 왜 경고가 나오는가

Windows의 SmartScreen은 **브라우저가 받은 파일에 붙이는 "인터넷에서 받음" 표시**를 보고, 처음 보는 프로그램이면 막는다. 프로그램 안에서 이것을 끌 방법은 없고, 있어서도 안 된다. 서명을 해도 평판이 쌓일 때까지는 나온다.

## 지금 쓸 수 있는 방법

| 방법 | 경고 | 누가 |
|---|---|---|
| [PowerShell 한 줄 설치](../README.ko.md#windows) | 없음. 브라우저를 거치지 않아 표시가 붙지 않는다 | 지금 바로 |
| 받은 msi나 zip의 속성에서 **차단 해제**(zip은 풀기 전에) | 없음 | 브라우저로 받은 사람 |
| 경고에서 **추가 정보 → 실행** | 처음 한 번 | msi를 바로 실행한 사람, zip을 이미 푼 사람 |
| Microsoft Store | 없음. Microsoft가 서명한다 | 아래 순서를 마친 뒤 |

- 배포 파일은 GitHub Actions가 이 저장소의 태그에서 만든다. SHA-256 목록과, 어느 커밋에서 만들었는지에 대한 증명(`gh attestation verify <파일> -R YuuuuuuYu/beanlens`)을 함께 올린다. 한 줄 설치는 SHA-256을 확인한다.
- 설치 파일(msi)도 서명하지 않아서 zip과 똑같이 경고가 나온다. 설치 파일로 바꾼다고 없어지지 않는다.
- Windows 11의 스마트 앱 컨트롤이 켜진 컴퓨터에서는 서명하지 않은 프로그램이 어떻게 받든 막힐 수 있다. Store에서 받은 것은 괜찮다.

## 누구에게나 신뢰받는 프로그램으로: Microsoft Store

경고가 완전히 없어지고, 돈이 들지 않고, 갱신도 저절로 되는 유일한 방법이다. 묶음(MSIX)은 이미 만들어 두었다. 배포 과정이 Windows에서 매번 만들고, 깔고, 띄워 본다.

1. [storedeveloper.microsoft.com](https://storedeveloper.microsoft.com)에서 **개인 개발자**로 등록한다. 무료이고, 신분증과 얼굴 사진으로 본인을 확인한다.
2. Partner Center에서 새 앱을 만들고 이름 `beanlens`를 예약한다.
3. **제품 ID** 화면의 세 값을 GitHub 저장소의 Settings → Secrets and variables → Actions → **Variables**에 넣는다.

   | Partner Center | 저장소 변수 |
   |---|---|
   | Package/Identity/Name | `STORE_NAME` |
   | Package/Identity/Publisher | `STORE_PUBLISHER` |
   | Package/Properties/PublisherDisplayName | `STORE_PUBLISHER_NAME` |

4. Actions에서 Release를 다시 실행하고, 결과의 `microsoft-store` 묶음을 받아 Partner Center에 올린다.
5. 제한된 기능의 까닭을 묻는 칸에 이렇게 적는다.
   - `runFullTrust`: 터미널, Gradle, Maven, git을 실행하는 개발 도구라서 필요하다.
   - `unvirtualizedResources`: 터미널에서 띄운 다른 개발 도구가 AppData에 쓴 파일이 이 앱 안에 갇히면 안 되기 때문에 필요하다.

심사가 끝나면 누구나 Store에서 받을 수 있다.

## 서명 인증서를 사지 않는 까닭

| 방법 | 비용 | 한국의 개인 개발자 | Windows 경고 |
|---|---|---|---|
| [Microsoft Store](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options) | 무료 | 가능 | **없음** |
| [Azure Artifact Signing](https://azure.microsoft.com/products/artifact-signing) | 월 9.99달러 | 불가. 개인은 미국과 캐나다만 | 평판이 쌓일 때까지 나옴 |
| [SignPath Foundation](https://signpath.org/terms) | 무료(오픈소스) | 가능. 다만 알려진 프로젝트인지 심사한다 | 평판이 쌓일 때까지 나옴 |
| OV/EV 인증서 | 연 150~400달러 이상 | 가능 | 평판이 쌓일 때까지 나옴. EV의 즉시 통과는 없어졌다 |

## 설치 파일 (msi)

- `packaging/windows/beanlens.wxs`를 WiX 5로 만든다. 지금 사용자에게만 깔아서 관리자 권한을 묻지 않는다.
- msi, PowerShell 한 줄, zip은 같은 프로그램이다. msi와 한 줄 설치는 서로를 이어받아서 앱 목록에 하나만 남는다.
- 배포할 때마다 Windows에서 새로 깔기, 덮어 깔기, 새 버전으로 갱신, 설치 화면을 눌러 다른 폴더에 깔기, 지우기를 해 본다(`msi-test.ps1`).

## macOS

0.7.0부터 만들지 않는다. 실제 Mac에서 확인할 수 없었고, 공증을 받지 않아 처음 실행이 막혔다. 소스에 macOS용 분기는 남아 있지만 시험하지 않는다.
