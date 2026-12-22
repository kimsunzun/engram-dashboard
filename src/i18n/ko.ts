// ADR-0372: Korean UI string table — a translation of `en.ts` (source of keys and placeholders).
// The `satisfies` line below checks the same keys and per-key `{word}` placeholder set at compile time. A label meant to stay English in Korean mode keeps its English text here.
// `slot.foreignContent` is read as source text by the shell test `foreign_word_is_the_one_the_frontend_shows` (`src-tauri/src/layout/tab_name.rs`): keep the file path and the one-line form `foreignContent: '…'`.

import { deepFreeze } from './deepFreeze'
import type { Translation } from './index'

/** `as const` keeps every value a literal type — the placeholder-set check against `en` reads the value literals. */
export const ko = {
  tab: {
    create: '새 탭',
    switch: '탭 전환',
    close: '탭 닫기: {name}', // Interpolation seed (ADR-0069).
    closeCmd: '탭 닫기', // Palette/menu label without interpolation — a key separate from the close seed.
    next: '다음 탭(순환)',
    rename: '탭 이름 변경',
  },
  slot: {
    setContent: '슬롯 콘텐츠 배치',
    // Key names follow the resulting layout — do not revert to axis abbreviations (splitH/splitV); the label↔layout wiring is in the registerSplit comment in slotCommands.ts.
    splitTopBottom: '가로 분할',
    splitLeftRight: '세로 분할',
    focus: '포커스',
    popout: '팝업으로 분리',
    empty: '비우기',
    close: '닫기',
    resolveSpatial: '공간 타깃 해소',
    fillAgentList: '에이전트 트리 열기',
    fillUsage: '사용량 한도 열기',
    fillReferenceGraph: '참조 그래프 열기',
    newContent: '새 콘텐츠', // ADR-0065 "New content ▶" submenu container label.
    renderModeSet: '렌더 모드 지정',
    renderModeClear: '렌더 모드 해제',
    domModeEnable: 'DOM 모드 켜기',
    domModeDisable: 'DOM 모드 끄기',
    domModeToggle: 'DOM 모드 전환',
    renderFailed: '이 슬롯을 표시하지 못했습니다 — 우클릭 메뉴로 비우거나 닫을 수 있습니다',
    scrollToBottom: '맨 아래로',
    // TRD S21-storage §6-2: a slot kind this version does not know — drawn as an icon plus this text (name and tooltip).
    foreignContent: '알 수 없는 내용',
  },
  window: {
    create: '새 창',
    close: '창 닫기',
    minimize: '창 최소화',
    maximize: '창 최대화',
    unmaximize: '창 원래 크기로',
    raise: '창 앞으로 내기',
    hideAll: '모든 창 숨기기',
    showAll: '모든 창 보이기',
    // Accessible names · tooltips of the title-row window buttons (TRD S26-window-chrome §7-4), separate from the command titles above.
    captionMinimize: '최소화',
    captionMaximize: '최대화',
    captionRestore: '이전 크기로 복원',
    captionHideAll: '모든 창 숨기기',
    captionClose: '창 닫기',
    // ADR-0102: surfaces the final failure after the bounded boot pull (list_tabs) retries are exhausted (never stuck on loading silently).
    loadFailed: '창을 불러오지 못했습니다 (label: {label}). 백엔드 연결을 확인하세요.',
    renderFailed: '화면을 그리는 중 오류가 났습니다',
    redraw: '다시 그리기',
    reload: '새로고침',
  },
  agent: {
    spawn: '에이전트 생성(spawn)',
    create: '에이전트 생성', // Reuses the value of the ADR-0078 create submenu container label.
    createTerminal: '클로드코드 터미널', // Always created in render mode Terminal (xterm PTY) (ADR-0078).
    createJson: '클로드코드 JSON', // Always created in render mode StreamJson (headless NDJSON→RichSlot) (ADR-0078).
    createCodex: '코덱스 터미널', // Always created in output mode Terminal (interactive TUI).
    createCodexJson: '코덱스 JSON', // Always created in output mode StreamJson (`codex app-server` resident JSON server).
    spawnInto: '스폰 + 배치',
    kill: '에이전트 종료',
    monitor: '에이전트 모니터링',
    connecting: '에이전트 연결 중…', // Only for a slot that has not received the roster and profile list yet — used only in this case (TRD S21-storage §6-8).
    // TRD S21-storage §6-8: the list arrived but has no profile with that id (deleted in the tree). Unlike connecting ("coming soon"), "nothing will come".
    noTarget: '대상 없음',
    monitoringLabel: '에이전트 모니터링 — 이 슬롯에 실행중 에이전트 배정',
    monitoringSearch: '에이전트 검색 (이름·경로)',
    noCandidates: '검색 결과 없음', // Running agents exist but the search misses.
    noRunning: '실행중 에이전트 없음 — 트리에서 에이전트를 생성/활성화하세요.',
    terminatedPlaceholder: '종료된 에이전트', // Chat input only — does not use the slot absence curtain text (SlotUnavailableVeil).
    inputPlaceholder: '메시지 입력 (Enter 전송 · Shift+Enter 줄바꿈)',
    // Only for the centered input of the empty state (ADR-0145); the bottom placement keeps inputPlaceholder, whose Enter/Shift+Enter hint must not disappear — so no merging into one key.
    emptyInputPlaceholder: '메시지를 입력하세요',
    treeLabel: '에이전트 트리',
    emptyList: '에이전트 없음 — 우클릭으로 생성',
    rowActivate: '활성화(spawn)', // reserved row.
    rowCancelReserved: '삭제', // reserved row.
    rowOpen: '열기', // running row.
    rowKill: '종료', // running row.
    rowRename: '이름 변경', // running/reserved row (ADR-0061 enrichment).
    rowRestart: '재시작 (준비 중)', // Disabled because there is no backend command.
    doubleClickToActivate: '더블클릭으로 활성화(spawn)', // reserved row title hint.
    rowFailedBadge: '실패',
    // Row glyph hover text / spoken name while waiting for the answer: reading the optimistic `Running` would restore by sound the lie removed from the screen.
    glyphPending: '진행 중…',
    // ── Last failure (ADR-0172 decision 5 table) ──
    // ★Do not hard-code texts in components (ADR-0173 §Impact)★: only `src/components/agent/failureKinds.ts` reads these keys.
    failureNoConversation: '이어받을 대화가 없습니다',
    failureNoConversationAction: '새 대화로 시작해야 합니다',
    failureSpawn: '에이전트를 띄우지 못했습니다',
    failureSpawnAction: '다시 시도해 보세요',
    failureEarlyExit: '이어받은 직후 종료됐습니다',
    failureEarlyExitAction: '다시 시도해 보세요',
    failureOther: '활성화에 실패했습니다',
    failureOtherAction: '다시 시도해 보세요',
    // One-line form (text + recommended action) shared by the tree hover and the slot exit screen.
    failureLine: '{reason} — {action}',
    // AgentList action failure inline messages — a distinct key per action. Do not collapse.
    activateFailed: '활성화 실패: {err}',
    openFailed: '열기 실패: {err}',
    openFailedNoSlot: '열기 실패: 활성 뷰/포커스 슬롯 없음', // Text separate from openFailed.
    openFailedNoEmptySlot: '열기 실패: 빈 슬롯이 없습니다 — 슬롯을 비우거나 새로 분할하세요', // No arbitrary clobbering of control or other agents' slots.
    killFailed: '종료 실패: {err}',
    cancelReservedFailed: '삭제 실패: {err}', // Same vocabulary as rowCancelReserved ('삭제'). // hangul-ok
    renameFailed: '이름 변경 실패: {err}', // ADR-0061 enrichment.
    reparentFailed: '이동 실패: {err}', // ADR-0072 tree hierarchy — drag reparenting.
    rename: '에이전트 이름 변경', // §5 LLM control — RenameProfile.
    cancelQueuedInput: '대기 입력을 목록에서 빼기', // ADR-0231 — the same command as the list ✕.
    interrupt: '응답 중단',
  },
  // Reference graph slot (ADR-0428).
  referenceGraph: {
    title: '참조 그래프',
    toolbar: '참조 그래프 도구',
    search: '이름으로 찾기',
    searchPlaceholder: '찾기…',
    kindAgent: '에이전트',
    kindPreset: '프리셋',
    kindInstruction: '지시서',
    kindSkill: '스킬',
    kindHook: '훅',
    kindSettings: '설정',
    kindFolder: '폴더',
    kindMissing: '없음',
    kindUnknown: '알 수 없음',
    unused: '미사용',
    refresh: '새로고침',
    fit: '맞춤',
    focusChip: '포커스: {name}',
    exitFocus: '포커스 끝내기',
    loading: '불러오는 중…',
    empty: '그래프가 비어 있습니다.',
    loadFailed: '참조 그래프를 불러오지 못했습니다: {err}',
    refreshFailed: '새로고침 실패: {err}',
    minimap: '그래프 개요',
    nodeDescription:
      'Enter 키 또는 스페이스바를 눌러 노드를 선택합니다. 그런 다음 화살표 키로 노드를 이동할 수 있습니다. Delete 키를 눌러 노드를 제거하고 Esc 키를 눌러 취소합니다.',
    edgeDescription:
      'Enter 키 또는 스페이스바를 눌러 연결선을 선택합니다. 그런 다음 Delete 키를 눌러 연결선을 제거하거나 Esc 키를 눌러 취소할 수 있습니다.',
    mountMissing: '마운트 없음',
    mountUnreadable: '마운트 읽을 수 없음',
    mountUnavailable: '마운트 사용 불가',
    nodeLabel: '{kind}: {name}',
    nodeLabelProblem: '{kind}: {name} (문제 있음)',
    tipPath: '경로: {path}',
    tipProblem: '문제: {code}',
    tipEdgeProblem: '{code} → {target}',
    tipBuiltin: '기본 제공',
    tipUnused: '미사용',
    tipMore: '외 {count}개',
    showCommand: '참조 그래프에서 보기',
    activateNodeCommand: '그래프 노드 선택',
    focusNodeCommand: '그래프 노드 포커스',
  },
  /**
   * Usage limit slot (TRD S21 usage-limit-slot §1-8). The daemon and wire carry only status codes and numbers; the text is made here (PRD R28·R31).
   * ★`{upstream}`·`{kind}` take the upstream original text and classification word untranslated (R31)★ — interpolation does not rescan the value, so a `{…}` inside stays literal.
   */
  usage: {
    vendorClaude: 'Claude',
    vendorCodex: 'Codex',
    windowFiveHour: '5시간',
    windowWeekly: '주간',
    stateNotInstalled: '설치 안 됨',
    stateNeedsLogin: '로그인 필요',
    // ★Do not assert the cause (TRD §6 #20)★: the cause set includes a login token without profile scope, so "logged out" or "account without limits" would mislead that user.
    stateUnavailable: '이 계정의 한도 정보를 받을 수 없음',
    stateFailed: '조회 실패',
    stateRejected: '거절됨 — {duration} 뒤',
    // Status sentence frame; `AfterWait` is only for the refusal whose head already carries the wait time with "—".
    sourceResponse: '응답',
    sourceError: '오류', // Not installed — the original text may be an execution error, not the vendor's response.
    withUpstream: '{status} — {source}: {upstream}',
    withUpstreamCode: '{status} — {source} ({code}): {upstream}',
    withUpstreamAfterWait: '{status} · {source}: {upstream}',
    withUpstreamCodeAfterWait: '{status} · {source} ({code}): {upstream}',
    withKind: '{status} ({kind})',
    withKindCode: '{status} ({kind} · {code})',
    withNextAttempt: '{sentence} · 다음 시도 {time}',
    statusLine: '{vendor} {sentence}',
    resetWaiting: '리셋됨 — 갱신 대기',
    resetWaitingShort: '리셋됨', // Only for the width step where only numbers remain.
    resetClock: '리셋 {time}', // The name of the reset time (tooltip · assistive technology) — the visible spot shows an hourglass instead of a word.
    resetDateTime: '{month}/{day} {time}', // A reset time that is not today — date only, no weekday.
    resetIn: '({duration} 뒤)', // The remaining time attached after the reset time in the popup.
    durationMinutes: '{minutes}분',
    durationHours: '{hours}시간',
    durationHoursMinutes: '{hours}시간 {minutes}분',
    durationDays: '{days}일',
    durationDaysHours: '{days}일 {hours}시간',
    ageJustNow: '방금',
    ageMinutes: '{minutes}분 전',
    ageHours: '{hours}시간 전',
    ageDays: '{days}일 전',
    stale: '{minutes}분 넘게 새로 들어오지 않은 값',
    refreshing: '갱신 중',
    refreshAll: '사용량 새로고침', // Name of the small display's ⟳ · the `usageSlot.refresh` title.
    refreshVendor: '{vendor} 사용량 새로고침', // The ⟳ of the popup's vendor head.
    plan: '플랜: {plan}',
    headSeparator: '·', // Between the plan and the age in the popup's vendor head.
    link: '사용량 페이지 ↗',
    linkTitle: '{vendor} 사용량 설정 페이지를 브라우저로 엽니다 — {url}',
    meterLabel: '{vendor} {window} 남은 양',
    meterValueText: '{pct}% 남음',
    // Accessible name of the summary button — read briefly instead of the bars and badges inside (a button's children are flattened for assistive technology).
    a11yWindow: '{window} {value}',
    a11yNoValue: '값 없음',
    a11yVendor: '{vendor} {first}, {second}',
    a11yVendorStatus: '{vendor} {first}, {second} ({status})',
    a11yStatusRefreshing: '{status}, {refreshing}',
    a11yTwoVendors: '{first} · {second}',
    popupLabel: '사용량 상세',
    hint: '클릭해서 표시할 항목 고르기',
    showOnSlot: '슬롯에 표시:', // Head of the display toggle row at the bottom of the popup.
    showVendor: '{vendor} 표시', // `usageSlot.toggle*` titles.
  },
  /**
   * Structured (chat) slot strings and that slot's command titles. ★No protocol words★ (event names, backend status strings, JSON) — see `docs/process/S21-codex-backend/trd-phase2a.md` §6-2; values state only facts the user reads.
   */
  chat: {
    // The three turn endings — ★distinct facts, never merge keys★: an interruption is not a failure, and unknown means "could not read the ending", not "failed".
    turnFailed: '응답이 실패로 끝났습니다',
    turnInterrupted: '응답이 중단됐습니다',
    turnUnknown: '응답이 끝났습니다 — 끝난 이유는 알 수 없습니다',
    // ADR-0244: the interrupt was sent and the turn end is awaited — it does not mean it stopped (turnInterrupted above says stopping).
    interrupting: '중단하는 중…',
    // Unknown event from the daemon: the direction is one-way, so the shell is always the side that lags and the cause can be asserted.
    unsupportedEvent: '표시할 수 없는 신호 {count}건 — 앱이 데몬보다 오래된 버전일 수 있습니다',
    // Queued input list (ADR-0231): the ✕ text is the same for both backends and every item — whether the text is withdrawn is the backend's call, so no warning (a handed-over codex item is not "discarded").
    queuedRemove: '목록에서 빼기',
    queuedMore: '외 {count}개',
    queuedListLabel: '보내기 대기 중인 입력', // Off-screen name (aria-label) — the list has no header line.
    sendCommand: '메시지 보내기',
    toolGroupSetExpanded: '도구 묶음 펼치기·접기',
    toolGroupSearch: '검색 {count}',
    toolGroupRead: '읽기 {count}',
    toolGroupList: '목록 {count}',
    toolGroupEdit: '편집 {count}',
    toolGroupCommand: '명령 {count}',
    toolGroupWeb: '웹 {count}',
    toolGroupAgent: '에이전트 {count}',
    toolGroupMcp: 'MCP {count}',
    toolGroupOther: '기타 {count}',
    toolGroupErrors: '오류 {count}',
    // ADR-0241: declines are kept apart from the error keys — a call that was not run and a call that failed are different facts.
    toolGroupDeclined: '거부 {count}',
    // ADR-0263: progressive form of a running group's head; when it ends this drops out and the per-kind counts remain as the past form.
    toolGroupRunning: '진행 중…',
    toolDeclined: '거부됨', // Badge — shared by both endings (Refused · Declined).
    // ADR-0241: Refused = attributed to the dashboard's refusal; Declined = a refusal not attributed to us (backend's own, or a file change restored/superseded). No backend name in the Declined text — frontend strings are backend-neutral (ADR-0004). When T-43 makes claude results end this way they use this text too.
    toolRefusedReason: '대시보드가 승인 요청을 처리하지 않아 실행되지 않음',
    toolDeclinedReason: '실행되지 않음',
    errorTitle: '오류',
    toolErrorBadge: '오류',
    toolInput: '입력',
    toolOutput: '출력',
    toolNoArgs: '인수',
    wait: 'Wait',
    droppedOutput: '이 출력 사건을 싣지 못했습니다',
  },
  /**
   * "Restore?" modal after an abnormal exit and the state file notices (TRD S21-storage §6-7). The sentences rest on the shell's contract (docs of `src-tauri/bindings/CrashCopyStatus.ts` · `RestoreStatusView.ts` · `StateFileStatus.ts`) — change both together.
   */
  restore: {
    title: '이전 화면을 복원할까요?',
    intro: '정상적으로 종료되지 않은 실행의 화면이 저장되어 있습니다.',
    savedAt: '저장 시각',
    windows: '창',
    tabs: '탭',
    count: '{count}개',
    accept: '이전 화면 복원',
    reject: '새로 시작',
    rejectWarning: '「새로 시작」을 고르면 저장된 이전 화면을 지웁니다. 되돌릴 수 없습니다.',
    // `durable:false` — this run saves nothing, so a refusal cannot delete the copy. Several causes (unreadable `state.json` · one saved by a newer version · copy not made), so no file name.
    rejectWarningNotSaving:
      '이번 실행은 화면 상태를 저장하지 않습니다. 「새로 시작」을 골라도 저장된 이전 화면은 그대로 남고, 다음 실행 때 다시 묻습니다.',
    working: '처리 중…',
    // Error kinds are not told apart — the shell's error string is not a contract that carries the kind.
    answerFailed: '답을 처리하지 못했습니다. 잠시 뒤 다시 시도해 주세요.',
    stateFileUnreadable:
      '화면 상태 파일(state.json)을 읽지 못해 기본 화면으로 시작했습니다. 이번 실행에서는 화면 상태를 저장하지 않으며, 다음 실행 때 다시 읽습니다.',
    // ADR-0291: a file written by a newer version is neither copied aside nor overwritten — it is a guard, so this run does not save (`saves:false`).
    stateFileNewer:
      '화면 상태 파일(state.json)이 이 앱보다 새 버전에서 저장한 것이라 기본 화면으로 시작했습니다. 이번 실행에서는 화면 상태를 저장하지 않으며, 파일은 그대로 둡니다.',
    // An "unusable file" is not only damage (unknown format, over the size cap also count) — do not assert one cause. A newer-version file goes to `stateFileNewer`.
    stateFileCorruptCopiedAside:
      '화면 상태 파일(state.json)이 사용할 수 없는 상태(손상 · 알 수 없는 형식 등)라 기본 화면으로 시작했습니다. 원래 파일 내용은 같은 폴더의 state.json.corrupt 에 남겨 두었습니다.',
    // ★Do not call the `.corrupt` of this case this run's backup★ — a file with that name was copied aside by an earlier run.
    stateFileCorruptNotCopied:
      '화면 상태 파일(state.json)이 사용할 수 없는 상태(손상 · 알 수 없는 형식 등)라 기본 화면으로 시작했습니다. 원래 파일은 따로 보관하지 못했습니다. 같은 폴더에 state.json.corrupt 가 있다면 이전 실행에서 남긴 것이며, 이번 파일의 백업이 아닙니다.',
    // Guard ⅱ (`saves:false` · `state_file:'ok'`). Several causes (write failure · unreadable copy · a newer version's copy in place) — do not assert one. "Asked again" = this run does not touch `state.json`, so it keeps no clean-exit mark and the next boot judges again.
    stateFileNotSaving:
      '정상적으로 종료되지 않은 이전 실행의 화면을 따로 보관하지 못해 이번 실행에서는 화면 상태를 저장하지 않습니다. 다음 실행 때 다시 묻습니다.',
    dismissNotice: '화면 상태 알림 닫기',
  },
  // The connection bands, their 「Reconnect」 and the LLM command titles (TRD S36 §3-3 · ADR-0356 · ADR-0395 · ADR-0399).
  connection: {
    head: '데몬에 연결하지 못했습니다.',
    refusedCause: '데몬이 이 앱의 인증을 거절했습니다',
    versionCause: '실행 중인 데몬이 이 앱과 버전이 다릅니다. 데몬을 끈 뒤 다시 연결하세요',
    // ADR-0395: the daemon's listener runs under another Windows account (the app sent nothing), or its account could not be read.
    otherAccountCause: '이 데몬은 다른 Windows 계정의 것입니다. 계정마다 데이터 폴더를 따로 쓰세요',
    accountUnverifiedCause:
      '데몬의 계정을 확인하지 못했습니다. 앱과 Engram을 같은 방식으로(둘 다 관리자 권한 또는 둘 다 일반 권한) 실행하세요',
    // ADR-0399: the last start was refused before a spawn — the data folder's drive cannot keep owner-only files, or its properties
    //   could not be read. Both name the fix.
    unprotectedVolumeCause:
      'Engram 폴더가 파일 권한을 저장하지 못하는 드라이브(FAT 또는 exFAT)에 있습니다. Engram을 종료하고 Engram 폴더(포터블 사본이면 exe가 든 폴더 전체)를 NTFS 드라이브로 옮긴 뒤 다시 시작하세요',
    volumeUnreadableCause:
      'Engram 폴더가 있는 드라이브의 속성을 읽지 못했습니다. Engram을 종료하고 Engram 폴더(포터블 사본이면 exe가 든 폴더 전체)를 NTFS 드라이브로 옮긴 뒤 다시 시작하세요',
    reconnect: '다시 연결',
    reconnecting: '연결 중…',
    dismiss: '알림 닫기',
    statusCmd: '연결 상태',
    reconnectCmd: '다시 연결',
  },
  keybindings: {
    popupClose: '팝업 닫기',
    renameCommit: '이름 변경 확정',
    renameCancel: '이름 변경 취소',
    listCommand: '단축키 목록',
    setCommand: '단축키 지정',
    resetCommand: '단축키 초기화',
    keyRunFailed: '단축키 {key}({command}) 실행 실패: {error}',
    dismissKeyRunFailed: '단축키 알림 닫기',
    rowsSkipped: 'keybindings.json의 일부 항목이 적용되지 않았습니다({count}개). 에이전트에게 keybindings.list로 확인해 달라고 하세요.',
    fileNewer: 'keybindings.json이 이 앱의 더 새 버전으로 저장되어 단축키 변경이 적용되지 않았습니다. 파일은 그대로 둡니다.',
    fileUnusable:
      'keybindings.json을 쓸 수 없어(손상, 알 수 없는 형식 등) 단축키 변경이 적용되지 않았습니다. 다음에 앱에서 단축키를 바꾸면 이 파일의 사본을 따로 보관합니다.',
    fileOversized: 'keybindings.json이 크기 제한을 넘어 단축키 변경이 적용되지 않았습니다. 파일을 직접 줄이거나 지우세요.',
    fileUnreadable: 'keybindings.json을 읽지 못했습니다. 이번 실행에서 앞서 읽은 단축키 변경은 그대로 적용됩니다.',
    dismissFileNotice: '단축키 파일 알림 닫기',
  },
  /** Native OS dialog titles — user-visible text outside the webview. */
  dialog: {
    pickAgentCwd: '에이전트 작업 디렉토리 선택',
  },
  common: {
    emptySlot: '- 비어있음 -',
    defaultTabName: 'View {index}', // Interpolation seed.
    // Repeated placeholder seed — the same token twice. For verifying global replace regressions (index.test.ts). ADR-0069.
    duplicatePreview: '{name} / {name}',
    viewLoading: 'View 로딩 중…',
    // Off-screen name (aria-label) of LoadingPanel — not visible text.
    loading: '로딩 중…',
    emptyResult: '(빈 결과)',
    copied: '복사됨',
    copy: '복사',
    codeCopy: '코드 복사',
    contentPrivate: '내용 비공개',
    noPath: '(경로 없음)',
  },
  // ADR-0462: the settings slot and its tab list.
  settings: {
    open: '설정 열기',
    title: '설정',
    tabPcConnection: 'PC 연결',
    tabShortcuts: '단축키',
    tabContextMenu: '우클릭 메뉴',
    comingSoon: '준비 중',
  },
  pcLink: {
    switch: '다른 PC와 연결',
    switchLine: '메일과 에이전트 목록을 내 다른 PC와 주고받습니다',
    requests: '확인이 필요한 요청',
    systemQuestions: '이 PC에 대한 질문',
    add: '추가',
    ignore: '무시',
    thisPc: '이 PC',
    name: '이름',
    nameHint: '다른 PC에 「{name}」로 표시됩니다',
    id: 'ID',
    otherPcs: '다른 PC',
    addPc: 'PC 추가',
    edit: '편집',
    editTitle: '「{name}」 편집',
    noPcs: '아직 추가한 다른 PC가 없습니다.',
    stateConnected: '연결됨',
    stateRequested: '상대 PC에서 이 PC를 추가하기를 기다리는 중',
    stateDisconnected: '연결 끊김',
    lastConnected: '마지막 연결: {when}',
    nearby: '근처 PC',
    nearbyOff: '「같은 네트워크」를 켜면 근처 PC를 찾습니다.',
    nearbyNone: '근처에서 찾은 PC가 없습니다.',
    knocks: '연결을 시도한 PC',
    knockLast: '마지막 시도: {when}',
    methods: '연결 방법',
    methodsSubtitle: '변경하면 이 PC가 다시 연결됩니다.',
    methodLan: '같은 네트워크',
    methodRelay: '릴레이 서버',
    methodDirect: '외부 직접 연결',
    methodLookup: '주소 조회 서버',
    helperDefault: '기본값 (n0)',
    port: '포트 {n}',
    descLan: '같은 네트워크의 PC를 찾습니다. Engram이 이 PC의 이름, ID, 로컬 네트워크 주소를 로컬 네트워크의 모든 기기에 알립니다. 서버를 거치지 않습니다.',
    descRelay: 'ID만으로 어디서나 연결합니다. 공유기를 사용하는 PC도 연결할 수 있습니다. 릴레이 운영자는 ID와 IP를 볼 수 있지만 내용은 볼 수 없습니다. 직접 운영하는 서버로 바꿀 수 있습니다.',
    descDirect: '서버 없이 IP:포트로 바로 연결합니다. 받는 PC의 공유기에서 이 포트를 열어야 합니다.',
    descLookup: '켜면 이 PC의 ID와 IP를 조회 서버에 등록합니다. 다른 릴레이를 쓰는 PC도 이 PC를 찾을 수 있습니다.',
    sameRelayNote: '주소 조회 서버가 꺼져 있으면 두 PC가 같은 릴레이 서버를 써야 합니다.',
    appConnection: '앱 연결',
    newKey: '새 ID 키 만들기…',
    newKeyLine: 'ID가 바뀌면 다른 모든 PC에서 이 PC를 다시 추가해야 합니다.',
    newKeyTitle: '새 ID 키를 만드시겠습니까?',
    newKeyConfirm: '새 키 만들기',
    turnOnHint: '연결하려면 「다른 PC와 연결」과 연결 방법을 켜세요.',
    tryAgain: '다시 시도',
    idHint: '상대 PC의 설정 › PC 연결 › 이 PC에서 ID를 복사해 여기에 붙여 넣으세요.',
    close: '닫기',
    connecting: '연결하는 중…',
    badId: '올바른 ID가 아닙니다.',
    ownId: '이 PC의 ID입니다.',
    alreadyAdded: '이미 추가된 PC의 ID입니다.',
    nameTooLong: '이름이 너무 깁니다. 더 짧은 이름을 사용하세요.',
    nameCharacters: 'PC 이름에는 공백, @, 보이지 않는 문자를 사용할 수 없습니다.',
    noResponse: '상대 PC에 연결하지 못했습니다. 상대 PC가 켜져 있는지, ID가 맞는지 확인하세요.',
    removeTitle: '「{name}」를 제거하시겠습니까?',
    removeLabel: '「{name}」 제거',
    removeNotSaved: '제거를 저장하지 못했습니다. 데몬이 다시 시작되면 해당 PC가 목록에 다시 나타날 수 있습니다.',
    staysListed: '해당 PC는 목록에 남아 있습니다.',
    alreadyRemoved: '해당 PC는 이미 제거되었습니다.',
    noEntry: '해당 PC는 추가되었지만 이 창에서는 취소할 수 없습니다. 추가하려던 것이 아니라면 목록에서 제거하세요.',
    discard: '버리기',
    leaveTitle: '변경 내용을 저장하시겠습니까?',
    leaveBody: '연결 방법에 저장하지 않은 변경 내용이 있습니다.',
    savingChanges: '변경 내용을 저장하는 중…',
    leaveConflict: '열려 있는 PC 연결 패널 두 곳에서 {field} 값이 서로 다릅니다. 먼저 각 카드에서 저장하거나 버리세요.',
    andMore: '외 {count}개',
    readFailedStale: '최신 상태를 읽지 못했습니다. 여기 표시된 내용이 최신이 아닐 수 있습니다.',
    moreWaiting: '{count}건 더 대기 중',
    popupClose: '닫기(거부)',
    saving: '저장하는 중…',
    adding: '추가하는 중…',
    ignoring: '무시하는 중…',
    retrying: '다시 시도하는 중…',
    cancelling: '취소하는 중…',
    removing: '제거하는 중…',
    allowing: '허용하는 중…',
    denying: '거부하는 중…',
    makingNewKey: '새 키를 만드는 중…',
    adopting: '넘겨받는 중…',
    accepting: '받아들이는 중…',
    startingFresh: '새로 시작하는 중…',
    noAnswerMethods: 'Engram이 제때 응답하지 않았습니다. 변경 사항이 저장되었을 수 있습니다.',
    noAnswerChange: 'Engram이 제때 응답하지 않았습니다. 변경되었을 수도 있고 그렇지 않을 수도 있습니다 — 목록을 확인하세요.',
    noAnswerName: 'Engram이 제때 응답하지 않았습니다. 이름이 바뀌었을 수 있습니다.',
    noAnswerSwitch: 'Engram이 제때 응답하지 않았습니다. 설정이 바뀌었을 수 있습니다.',
    noAnswerIgnore: 'Engram이 제때 응답하지 않았습니다. 해당 PC가 무시되었을 수 있습니다.',
    noAnswerAnswer: 'Engram이 제때 응답하지 않았습니다. 답변이 기록되었을 수 있습니다.',
    noAnswerNewKey: 'Engram이 제때 응답하지 않았습니다. 새 ID가 만들어졌을 수 있습니다 — 「이 PC」를 확인하세요.',
    noLongerWaiting: '이 요청은 더 이상 대기 중이 아닙니다.',
    ignoreGone: '해당 PC는 더 이상 목록에 없습니다.',
    refusedAdd: 'PC를 추가하지 못했습니다.',
    refusedRedial: '다시 시도하지 못했습니다.',
    refusedAddCancel: 'PC 추가를 취소하지 못했습니다.',
    refusedRename: 'PC 이름을 바꾸지 못했습니다. 바뀐 것은 없습니다.',
    refusedSetAddress: '주소를 바꾸지 못했습니다.',
    refusedSetAddressAfterRename: '이름은 저장했지만 주소는 바꾸지 못했습니다.',
    refusedRemove: 'PC를 제거하지 못했습니다.',
    refusedSetting: '설정을 바꾸지 못했습니다.',
    refusedAnswer: '답변을 보내지 못했습니다.',
    refusedIgnore: 'PC를 무시하지 못했습니다.',
    refusedNewKey: '새 ID 키를 만들지 못했습니다.',
    refusedOther: '작업을 마치지 못했습니다.',
    refusedAppliedFailed: '승인은 기록되었지만 변경 사항을 적용하지 못했습니다.',
    reaskedAsked: '바뀐 것은 없습니다 — 이 요청이 이제 다른 일을 하게 되어 다시 물었습니다.',
    reaskedPending: '바뀐 것은 없습니다 — 같은 변경이 이미 다른 요청으로 대기 중입니다.',
    reaskedNotAsked: '바뀐 것은 없습니다 — 이 요청이 이제 다른 일을 하게 되었지만 다시 묻지 못했습니다.',
    refusalLinkOff: '「다른 PC와 연결」과 연결 방법을 켠 뒤 다시 시도하세요.',
    refusalLinkDown: '지금은 PC 연결이 실행되고 있지 않습니다.',
    refusalCheckValue: '값을 확인하고 다시 시도하세요.',
    refusalNotListed: '더 이상 목록에 없습니다.',
    refusalTryAgain: '다시 시도하세요.',
  },
  peers: {
    refresh: '새로 고침',
    loading: 'PC 목록을 읽는 중…',
    readFailed: 'PC 목록을 읽지 못했습니다.',
    copy: '복사',
    copied: '복사됨',
    onlineOnline: '온라인',
    onlineOffline: '오프라인',
    onlineRefused: '거부됨',
    onlineVersionMismatch: '버전 불일치',
    onlineDuplicateIdentity: '신원 중복',
    onlineEndpointError: '연결 오류',
    onlineUnknown: '알 수 없는 상태 ({word})',
    add: 'PC 추가',
    address: '주소',
    save: '저장',
    cancel: '취소',
    rename: '이름 변경',
    editAddress: '주소 편집',
    remove: '제거',
    askedBy: '에이전트 {id}…의 요청 (이름: {name})',
    askedByNoName: '에이전트 {id}…의 요청',
    askedBySystem: 'Engram의 요청',
    answeredApproved: '승인함: {what}',
    answeredDenied: '거부함: {what}',
    origin: '{pc}에서 메일을 받은 뒤',
    kindAdd: 'PC 추가',
    kindSetNetwork: '네트워크 설정 변경',
    kindRegenerateKey: '새 ID 키 만들기',
    kindRename: 'PC 이름 변경',
    kindAcceptList: '신뢰 PC 목록을 지금 상태로 받아들이기',
    kindAdopt: '다른 기기 ID로 저장된 이 계정의 신원 넘겨받기',
    kindUnknown: '요청 ({word})',
    approve: '허용',
    deny: '거부',
    denyAndStop: '거부하고 다시 묻지 않기',
    acceptList: '받아들이기',
    notNow: '나중에',
    notThisRun: '이번 실행에서는 묻지 않기',
    adopt: '넘겨받기',
    startFresh: '새로 시작',
    knockCount: '시도 횟수: {count}',
    network: '네트워크 설정',
    regenerate: '새 ID 키 만들기',
    startFreshConfirm: '새로 시작하면 이 PC에 새 ID와 빈 신뢰 PC 목록이 생깁니다. 다른 기기 ID로 저장된 신원은 그대로 남습니다. 그런 다음 연결할 PC를 여기에서 추가하고, 각 PC에서도 이 PC의 새 ID를 추가하세요.',
    confirmAgain: '한 번 더 눌러 확인',
    regenerated: '이 PC의 ID는 이제 {id}입니다. 다른 모든 PC에서 옛 ID를 지우고 이 PC를 다시 추가하세요.',
    startedFresh: '이 PC의 ID는 이제 {id}입니다. 연결할 PC를 여기에서 추가하고, 각 PC에서도 이 PC의 새 ID를 추가하세요.',
    networkMoved: '적용됨 — 요청 이후 바뀐 설정을 요청한 값으로 덮어썼습니다: {fields}',
    done: '완료',
    endpointError: '연결 오류: {error}',
    stateNotStarted: 'PC 연결이 시작되지 않았습니다.',
    stateNoIdentity: '이 PC에 아직 ID가 없습니다.',
    stateKeyUnreadable: '이 PC의 ID 키를 읽을 수 없습니다. 새 키를 만들면 다른 모든 PC에서 이 PC를 다시 추가해야 합니다.',
    stateKeyTransient: '이 PC의 ID 키를 지금은 읽을 수 없습니다 — Engram이 계속 다시 시도합니다.',
    stateAdoptOrFresh: '이 계정에 다른 기기 ID로 저장된 신원이 있습니다. 아래 요청에 답하세요.',
    stateIdentityInUse: '이 PC의 같은 계정에서 실행 중인 다른 Engram이 이 신원을 쓰고 있습니다.',
    stateListRefused: '신뢰 PC 목록을 불러오지 못했습니다.',
    stateListChangedOutside: '신뢰 PC 목록이 Engram 밖에서 바뀌었습니다 — 받아들일 때까지 다른 PC와의 연결은 꺼져 있습니다.',
    stateListCorrupt: '신뢰 PC 목록이 손상되었습니다 — 빈 목록을 받아들일 때까지 다른 PC와의 연결은 꺼져 있습니다.',
    stateUnavailable: 'PC 연결을 사용할 수 없습니다.',
    stateOther: 'PC 연결 상태: {word}',
  },
} as const

ko satisfies Translation<typeof ko>

deepFreeze(ko)
