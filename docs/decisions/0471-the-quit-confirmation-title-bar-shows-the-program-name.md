# ADR-0471: The Quit confirmation title bar shows the program name Engram, not the heading again

- Status: Accepted (2026-12-08, basis: user decision 2026-12-08 after a convention survey)
- Related: Amends ADR-0456 (decision 2, the title bar text) · ADR-0301 (the OS window title keeps the product word Engram) · ADR-0444 (the display name stays Engram)

## Context
ADR-0456 decision 2 gave the Quit confirmation the title bar text "Quit Engram" (ko 「Engram 종료」) and the heading "Quit Engram?" (ko 「Engram을 종료할까요?」). Testing the dialog, the user found the two say the same thing: 「여기서 타이틀 제목이 quit agent로 동일한데 탭쪽은 확인? 이나 뭐 다른걸로 해야되지 않음?」. A convention survey was run on request (「일단 팝업 관례 확인해봐.」). The user then weighed renaming the display name to "Engram Dashboard" and, after being shown that ADR-0301 and ADR-0444 keep "Engram" for window titles and the tray, chose to keep one name: 「ㅇㅇ engram으로 통일해. 너무 중복되는것들이 많지만 뭐 어쩌겠어.」.

## Decision
1. The Quit confirmation's title bar text is the program name "Engram" in both UI languages (the name is not translated). The heading, body, buttons and check of ADR-0456 decision 2 are unchanged.
2. The display name stays "Engram" everywhere it is shown today; renaming the product is not part of this decision.

## Rejected alternatives
- Keep "Quit Engram" (the command name) — it repeats the heading; the Microsoft Confirmations guideline below says to use the program name in that case (rejected directly by the user).
- Title bar "Engram Dashboard" (or that name app-wide) — window titles (ADR-0301, "<tab> - Engram:<n>") and the tray (ADR-0444) use "Engram"; the user chose one name over a second one in dialogs only (rejected directly by the user).
- Keep the title "Quit Engram" and rewrite the heading to the consequence ("Stop the daemon and all running agents?") — also follows the guideline, but the body line then has to be rewritten too; shown to the user as the alternative and not chosen (weak, rejected directly by the user).
- "Exiting Engram" (qBittorrent's `Exiting qBittorrent`) — no guideline backs a gerund title (weak).
- A generic "Confirm" — Microsoft allows starting a title with "Confirm" only when it adds clarity, and apps pick a situation-specific title instead (OBS Studio `ConfirmExit.Title` = "Active Outputs") (weak).

## Rationale
- Microsoft Windows UX guidelines, Confirmations (learn.microsoft.com/en-us/windows/win32/uxguide/mess-confirm): "Use the title to identify the command or feature where the confirmation came from", and "If that title would be redundant or confusing with the main instruction, use the program name instead."; also "Remove redundant text".
- `TASKDIALOGCONFIG.pszWindowTitle`: when NULL, Windows shows the executable's file name — the program name is the platform default.
- Electron `dialog.showMessageBox` on Windows uses the app name when no title is given (`shell/browser/ui/message_box_win.cc`; read at the source).
- WinUI dialog guidance: "Don't repeat the title with slightly different wording."

## Consequences / invariants
- `ui_text::quit_confirm_text` keeps `title` = "Engram" for every language; the heading carries the question.
- Window titles, the tray tooltip and the other dialog titles keep "Engram" (ADR-0301, ADR-0444).
