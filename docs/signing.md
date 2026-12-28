# 배포와 서명

기준: 2026년 12월

## 지금

- 배포 파일은 GitHub Actions가 이 저장소의 태그에서 만든다. SHA-256 목록과, 어느 커밋에서 만들었는지에 대한 증명(`gh attestation verify <파일> -R YuuuuuuYu/beanlens`)을 함께 올린다.
- 코드 서명과 macOS 공증은 하지 않는다. 브라우저로 받으면 처음 실행할 때 경고가 나온다.
- 한 줄 설치([install.ps1](../install.ps1), [install.sh](../install.sh))는 경고를 거치지 않는다. 경고를 끄거나 지우는 것이 아니라, 브라우저가 붙이는 "인터넷에서 받음" 표시가 처음부터 붙지 않는다. 대신 SHA-256을 확인한다.
- Windows 11의 스마트 앱 컨트롤이 켜진 컴퓨터에서는 서명하지 않은 프로그램이 어떻게 받든 막힐 수 있다.

## 서명으로 풀 수 있는가

| 방법 | 비용 | 한국의 개인 개발자 | Windows 경고 |
|---|---|---|---|
| [Microsoft Store](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation) | 개인 등록 무료 | 가능 | **없음.** Microsoft가 서명한다 |
| [Azure Artifact Signing](https://azure.microsoft.com/products/artifact-signing) | 월 9.99달러 | 불가. 개인은 미국과 캐나다만 | 평판이 쌓일 때까지 나옴 |
| [SignPath Foundation](https://signpath.org/terms) | 무료(오픈소스) | 가능. 다만 알려진 프로젝트인지 심사한다 | 평판이 쌓일 때까지 나옴 |
| OV/EV 인증서 | 연 150~400달러 이상 | 가능 | 평판이 쌓일 때까지 나옴. EV의 즉시 통과는 없어졌다 |
| Apple Developer Program (macOS 공증) | 연 99달러 | 가능 | macOS의 경고가 없어진다 |

## 계획

1. 지금은 한 줄 설치를 기본으로 안내한다.
2. 쓰는 사람이 늘면 Microsoft Store에 올린다. 돈이 들지 않고 경고가 완전히 없어지는 유일한 길이다. MSIX 묶음과 개발자 계정(신분증 확인)이 필요하다. 터미널과 빌드 도구를 띄우므로 `runFullTrust` 권한의 까닭을 적어 심사받아야 한다.
3. macOS에서 쓰는 사람이 생기면 Apple Developer Program에 가입하고 배포 과정에 공증을 넣는다.
