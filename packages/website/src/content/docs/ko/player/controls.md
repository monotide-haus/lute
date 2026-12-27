---
title: 플레이어 컨트롤
description: 기본 키보드, 마우스, touch와 gamepad 매핑, auto, skip, backlog와 저장 컨트롤입니다.
---

`@lute-lang/player-web`은 device event를 코어의 device-independent `PlayerAction`으로 변환합니다. 게임에 다른 매핑이 필요하면 custom `InputMap`을 입력 레이어에 제공합니다. 메뉴가 열려 있을 때 UI widget이 키보드 event를 소비합니다.

## 기본 키보드 매핑

| 키 | 동작 |
| --- | --- |
| `Enter`, `Space` | Advance; 입력 중이면 line을 reveal하고 표시 후에는 release합니다 |
| `A` | auto mode 전환 |
| `S` | skip mode 전환 |
| `Control` (누르는 동안) | skip 유지; 놓으면 normal로 돌아갑니다 |
| `Escape` | 메뉴 열기 |
| `PageUp`, 마우스 휠 위 | backlog 열기 |
| `F5` / `F9` | quick save / quick load |
| `H` | UI 표시/숨김 |
| `Backspace` | input point 하나 롤백 |
| `1`–`9` | 제시된 경우 option id `1`–`9` 선택 |

화면에서는 화살표 키와 `Tab`이 focus를 옮기고 `Enter`나 `Space`가 focus된 컨트롤을 누릅니다. slider에서는 `Left`와 `Right`(`Home`, `End`)가 값을 바꾸고 `Up`과 `Down`은 다음 컨트롤로 옮깁니다. choice에서는 `Up`과 `Down`이 고를 수 있는 option 사이를 옮기고 `Enter`가 focus된 option을 고릅니다. choice 위에 화면이 열려 있으면 키는 화면에만 전달됩니다. 플레이어는 element에 focus가 있을 때 키를 읽습니다.

## 마우스와 touch

- 기본 클릭 또는 tap은 advance합니다. 입력 중인 line은 먼저 reveal하고 표시된 line은 release합니다.
- 아래 방향 swipe와 휠 위는 backlog를 엽니다.
- 기본 클릭을 500ms 길게 누르면 메뉴를 엽니다.
- 가운데 클릭은 UI를 숨기고 오른쪽 클릭은 메뉴를 엽니다.
- touch도 같은 pointer event를 사용합니다.
- button, 설정, choice option을 클릭하거나 tap하면 그 대상만 반응합니다. advance하지 않고, 메뉴를 열지 않으며, 길게 누르기나 swipe로도 세지 않습니다. stage의 다른 곳을 클릭하면 advance합니다.

## Gamepad

마운트된 플레이어는 표준 매핑 gamepad 중 첫 번째 연결 장치를 프레임마다 한 번 읽고 button 누름 edge에서 동작을 발생시킵니다.

| 버튼 | 동작 |
| --- | --- |
| A (0) | Advance; choice에서는 focus된 option 선택 |
| B (1) | 메뉴 열기 |
| Y (3) | Backlog 열기 |
| LB (4) | 롤백 |
| RB (5, 누르는 동안) | Skip 유지 |
| Start (9) | 메뉴 열기 |
| D-pad (12–15), 왼쪽 stick | choice에서 option 사이 이동 |

플레이어가 gamepad를 처음 읽을 때 이미 눌려 있는 button은 아무 동작도 하지 않으며, button을 누르고 있어도 advance가 반복되지 않습니다. 누르고 있던 RB의 skip은 gamepad 연결이 끊기거나 창이 focus를 잃으면 멈춥니다. 연결이 끊기면 edge 검출이 초기화됩니다.

왼쪽 stick은 한 번 밀 때 한 칸 움직입니다. 절반 넘게 밀면 움직이고, 가운데 근처로 돌아온 뒤에야 다음 칸으로 갑니다. choice와 화면 밖에서 D-pad와 stick은 아무 동작도 하지 않습니다.

화면이 열려 있는 동안 pad는 키보드를 따릅니다. D-pad와 왼쪽 stick은 화살표 키입니다(focus를 옮기고, 좌우로 focus된 slider를 바꾸고, 상하로 backlog를 스크롤합니다). A는 focus된 컨트롤을 누르고(`Enter`), B와 Start는 modal을 닫고(`Escape`), Y는 backlog를 한 페이지 위로 스크롤합니다(`PageUp`). LB와 RB는 아무 동작도 하지 않습니다.

## 모드

auto mode는 voice가 끝난 뒤(있다면) `settings.autoDelay`초를 기다리고 표시된 line을 release합니다. 입력이나 overlay는 대기 중인 auto를 취소합니다. skip mode는 `read`(기본값: 읽지 않은 line에서 중지) 또는 `all`입니다. 두 모드 모두 choice, bridge, idle에서 멈추며 skip은 시각 효과를 끝 상태로 즉시 이동시킵니다.

machine의 line 진행은 두 단계입니다. 입력 중 advance는 `line.reveal`을, 완전히 표시된 뒤 advance는 `line.release`를 발생시킵니다. 확인 입력을 직접 받는 presenter는 `confirmsLines: true`를 선언하거나(타이핑 중 advance를 보관했다가 line이 표시되면 해제로 적용), 호스트가 `linePacing: "presenter"`를 선택할 수 있습니다. 이때는 presenter의 `showLine` 완료가 line을 해제하고 advance와 auto 타이머는 line에 관여하지 않습니다.

## Backlog와 읽기 기록

backlog를 열면 overlay와 auto/countdown 동작이 일시 중지됩니다. backlog entry에는 `lineId`, 원래 line의 `voiceKey`, speaker name, text, `hasVoice`가 있습니다. 음성 replay는 `lineId`가 아니라 이 `voiceKey`로 파일을 해석하며 runtime state를 바꾸지 않습니다. profile은 읽은 line id set을 저장하며 host는 `replayVoice`로 음성을 다시 재생할 수 있습니다.

## 저장과 quick save

`F5`는 `quickSave`, `F9`는 `quickLoad`를 보냅니다. 저장 화면은 번호 슬롯 1~24를 한 페이지에 여섯 개씩 보여 주고 overwrite와 delete를 확인합니다. 불러오기 화면은 quick, auto 저장을 포함해 저장된 항목만 한 페이지에 여섯 개씩 보여 줍니다. 읽을 수 없는 저장은 두 화면 모두 그렇다고 표시하고, 불러오기 화면은 그 저장에 불러오기 버튼을 두지 않습니다. 저장 목록 자체를 읽지 못하면 빈 슬롯 대신 읽지 못했다고 알립니다. 저장, 삭제, 불러오기가 실패하면 짧은 알림이 뜨고 이야기는 이어집니다([저장이 실패할 때](/ko/player/custom-hosts/#저장이-실패할-때) 참고). `mountPlayer`는 `storageKey`를 사용해 브라우저 local storage에 저장합니다. 자세한 저장 형식은 [커스텀 호스트](/ko/player/custom-hosts/#저장과-프로필-데이터)를 참고하세요.

## Custom UI용 action 이름

코어는 `advance`, `toggleAuto`, `toggleSkip`, `skipHold`, `rollback`, `openBacklog`, `openMenu`, `openSave`, `openLoad`, `openSettings`, `quickSave`, `quickLoad`, `hideUI`, `choose`, `close`, `newGame`, `continue`, `toTitle`, `saveSlot`, `loadSlot`, `deleteSlot`, `confirm`, `pickIdle`, `replayVoice`, `setSettings`, `send`(idle이나 엔딩에서의 런타임 입력, 거부되면 기록만 하고 아무것도 바꾸지 않음)를 받습니다.
