# 다품집 (DapumZip)

광고 없는 윈도용 압축 프로그램입니다.

- **만들기** — zip, 용량에 맞춰 나눈 zip(`z01`, `z02` … `zip`), 암호(AES-256)
- **풀기** — zip, 7z, rar, tar, gz, bz2, xz, zst, lzh, iso, cab, arj
- **압축 안의 파일 고치기** — 목록에서 두 번 눌러 열고 저장하면 압축에 다시 들어갑니다. 저장할 때마다 사본을, 처음 고칠 때는 고치기 전 것까지 따로 남깁니다.
- 옛 프로그램이 만든 압축의 깨진 한글 이름과 맥에서 풀어진 한글 이름을 바로잡습니다.
- 윈도 화면 언어가 한국어면 한국어로, 아니면 영어로 나옵니다. 「⋯」 메뉴에서 「English」나 「한국어」를 눌러 직접 고를 수도 있습니다.
- 모든 코어를 쓰고, 이미 압축된 파일(그림·영상·hwpx)은 다시 압축하지 않습니다.

쓰다가 마음에 드시면 [깃허브 저장소](https://github.com/chokr0078/dapum-zip)에서 스타(Star)를 눌러 주세요.

## 받기

[가장 새 버전 받기](https://github.com/chokr0078/dapum-zip/releases/latest) · [화면 사진과 자세한 설명](https://tools.chokyoungrae.com/tools/dapumzip/)

**English** — DapumZip is a free archive program for Windows. Double-click a file inside a zip, edit it and save, and the change goes straight into the zip. The program is in English unless Windows is in Korean. [Download](https://github.com/chokr0078/dapum-zip/releases/latest) · [Details in English](https://tools.chokyoungrae.com/en/tools/dapumzip/)

## 쓰는 법

`DapumZip.exe` 를 실행하면 창이 열립니다. 압축 파일을 끌어다 놓으면 목록이 열리고, 다른 파일이나 폴더를 놓으면 새로 압축합니다. 설치는 없고, `engine` 폴더는 실행 파일 옆에 그대로 두어야 합니다.

창 오른쪽 위 「⋯」에서 「오른쪽 클릭 메뉴 등록」을 누르면 탐색기에 다음이 나옵니다. 지금 사용자에게만 등록되고, 같은 메뉴에서 해제하면 등록한 것만 지웁니다. 윈도 11의 새 메뉴에서는 「추가 옵션 표시」 안에 있습니다.

| 고른 것 | 메뉴 |
|---|---|
| 압축 파일 | 여기에 풀기 · 폴더로 풀기 |
| 파일·폴더 | zip으로 압축 · 나눠서·암호로 압축… |

고친 사본은 `%LOCALAPPDATA%\DapumZip\고친 사본`(영어 화면이면 `Edited copies`)에 있습니다. 저절로 지우지 않습니다. **암호를 건 압축 안의 파일을 고쳐도 사본은 암호 없이 남습니다.** 고친 것과 고치기 전 것이 모두 남으니, 남이 보면 안 되는 문서라면 고친 뒤에 사본을 지우세요.

최근에 연 압축 파일 15개의 위치는 `%LOCALAPPDATA%\DapumZip\최근.txt` 에 기억합니다. 프로그램을 지울 때는 `%LOCALAPPDATA%\DapumZip` 폴더도 함께 지우세요.

## 정보와 새 버전

「⋯」의 「정보…」에 버전과 라이선스가 있습니다. 하루에 한 번 깃허브에 접속해 새 버전이 있는지 봅니다. 보내는 정보는 프로그램 이름뿐이고, 「정보」에서 끌 수 있습니다. 새 버전은 알리기만 하며, 「받아서 바꾸기」를 누를 때만 받습니다. 새 버전이 나오면 그날 한 번 제목 표시줄로 알리고, 그 뒤에는 「정보」에서 볼 수 있습니다.

## 알아 둘 것

- zip 은 암호를 걸어도 파일 이름이 보입니다.
- 나눠진 zip 과 zip 이 아닌 압축은 고칠 수 없습니다. 그 안의 파일을 고치면 사본만 남습니다.
- 탐색기로 끌어서 꺼내기는 아직 없습니다.

## 백신이 경고할 때

0.1.1 판의 파일을 여러 백신으로 검사하는 [VirusTotal](https://www.virustotal.com)에 올린 결과입니다(2026년 12월 29일 확인).

`DapumZip.exe`는 백신 67곳 가운데 **65곳이 정상으로 판단했고, Microsoft, SecureAge 두 곳만 경고했습니다.**

나머지 파일은 검사한 백신이 모두 정상으로 판단했습니다.

**이런 경고는 잘못된 것(오탐)입니다.** 바이러스나 정보를 빼내는 기능은 없습니다.

- **Microsoft**의 경고 이름은 `Trojan:Win32/Wacatac.B!ml`입니다. `ml`은 기계 학습(machine learning)을 뜻합니다. 파일의 특징만 보고 짐작한 결과라는 표시입니다.
- 윈도 11에 든 Microsoft Defender로 직접 검사했을 때는 걸리지 않았습니다. 그래도 컴퓨터에 따라 윈도가 받는 것을 막을 수 있습니다.
- **SecureAge**는 `Malicious`라고만 적고 이유를 밝히지 않았습니다.
- 개인이 만든 새 프로그램이라 받은 사람이 적고, 만든 곳을 증명하는 유료 전자 서명이 없습니다. 짐작으로 검사하는 백신은 이런 파일을 의심하곤 합니다.
- 소스 코드를 모두 공개하니 무엇을 하는 프로그램인지 누구나 확인할 수 있습니다.
- 이 저장소의 [Releases](https://github.com/chokr0078/dapum-zip/releases) 와 [연장통(= 툴박스)](https://tools.chokyoungrae.com/)에서 받은 파일에만 해당하는 말입니다. 다른 곳에서 받았다면 지우고 다시 받으세요. 백신은 끄지 마세요.

**Antivirus warnings** — Results for version 0.1.1 on [VirusTotal](https://www.virustotal.com), checked on December 29, 2026. `DapumZip.exe`: **65 of 67 engines found nothing. Only Microsoft and SecureAge gave a warning.** No engine gave a warning about the other files. **Such a warning is a false alarm.** The program contains no virus and nothing that steals your information. **Microsoft** reported `Trojan:Win32/Wacatac.B!ml`. The `ml` stands for machine learning. It means the result is a guess based on what the file looks like. Microsoft Defender in Windows 11 found nothing when I scanned the file with it. Even so, Windows may block the download on some computers. **SecureAge** reported only `Malicious` and gave no reason. It is a new program by one person, so few people have downloaded it, and it has no paid digital signature to prove who made it. Engines that rely on guesses often suspect such files. All of the source code is public, so anyone can check what the program does. This applies only to files from this repository's Releases page or the Toolbox (= Yeonjangtong) site. Please keep your antivirus on.

## 직접 만들기

Rust(MSVC)와 윈도 SDK 가 있으면 됩니다.

```
python -X utf8 tools/build.py
python -X utf8 tools/make_dist.py
```

검사는 `tests` 폴더에 있습니다. `cross_check.py` 는 7-Zip·반디집·윈도 tar·파이썬과 서로 만들고 풀어 보고, `window_check.py` 는 실제 창을 띄워 봅니다.

## 라이선스

다품집은 MIT 라이선스입니다. 실행 파일에 들어간 공개 부품의 라이선스는 `THIRD-PARTY.txt` 에 있습니다. zip 이 아닌 형식은 함께 든 7-Zip(`engine\7zz.exe`, LGPL 과 unRAR 제한)이 풉니다. 7-Zip 26.06 의 소스를 고치지 않고 빌드한 것이며, 소스는 <https://github.com/ip7z/7zip/releases/tag/26.06> 에서 받을 수 있습니다. 라이선스 전문은 `engine\7-Zip-License.txt` 에 있습니다.
