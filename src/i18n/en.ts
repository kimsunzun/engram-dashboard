// ADR-0372: the source UI string table — namespaced `key → English text`. Its type is the key and placeholder contract
//   (`StringKey`, `Placeholders` in `index.ts`); `ko.ts` must have exactly these keys and, per key, the same placeholder set.
//
// Namespace = UI domain, one level deep (tab/slot/agent/common …).
// Labels use sentence-style capitalization ("Close tab"). Placeholder grammar: `WORD_PLACEHOLDER` in `index.ts`.
// Punctuation: complete sentences (messages, tooltips, notices, body text) end with a period; labels, buttons, menu items, titles, fragments, values ending in outside text (`{err}`, `{url}`) and values embedded into other values (`{status}`, `{sentence}`) do not.
// `slot.foreignContent` must equal the shell's `Foreign` tab-name word. The shell test `foreign_word_is_the_one_the_frontend_shows`
//   (`src-tauri/src/layout/tab_name.rs`) reads this file and `ko.ts` as text (ADR-0373): keep the file path and the one-line
//   form `foreignContent: '…'`, with no `'` in the value.

import { deepFreeze } from './deepFreeze'

/**
 * `as const` keeps every value a literal type — `index.ts` reads the placeholders out of the value literals to type `params`
 * (widening the values to `string` silently drops all param checking).
 */
export const en = {
  tab: {
    create: 'New tab',
    switch: 'Switch tab',
    close: 'Close tab: {name}', // Interpolation seed (ADR-0069).
    closeCmd: 'Close tab', // Palette/menu label without interpolation — a key separate from `close`.
    next: 'Next tab (cycle)',
    previous: 'Previous tab (cycle)',
    switchByIndex: 'Switch to tab by number',
    rename: 'Rename tab',
    movedAway: 'the tab is in another window now', // Reason clause of `commandFailure.failed`. "another window" = Chrome's tab menu.
  },
  slot: {
    setContent: 'Set slot content',
    // Key names follow the resulting layout — do not revert to axis abbreviations (splitH/splitV). Labels follow the vim
    //   convention (ADR-0140), so h/v would point the other way (wiring = the `registerSplit` comment in slotCommands.ts).
    splitTopBottom: 'Split horizontally',
    splitLeftRight: 'Split vertically',
    focus: 'Focus',
    focusNext: 'Focus next slot', // VS Code: "Focus Next Part", "Focus Previous Part".
    focusPrevious: 'Focus previous slot',
    toggleExpand: 'Expand / collapse slot', // Orca: "Expand / collapse pane"; its menu "Expand Pane", "Collapse Pane"; its tab button "Collapse pane".
    expand: 'Expand slot',
    collapse: 'Collapse slot',
    popout: 'Pop out',
    empty: 'Clear',
    close: 'Close',
    closeOrTab: 'Close slot', // Windows Terminal: "Close pane", which also closes the tab with its last pane.
    resolveSpatial: 'Resolve spatial target',
    fillAgentList: 'Open agent tree',
    fillUsage: 'Open usage limits',
    fillReferenceGraph: 'Open reference graph',
    newContent: 'New content', // ADR-0065 "New content ▶" submenu container label.
    newContentLibrary: 'Library', // ADR-0514 "New content ▶ Library ▶" container label.
    newContentTerminal: 'Terminal', // "New content ▶ Terminal ▶" container label.
    newContentTerminalPick: 'Terminal…', // A phone's "New content ▶ Terminal…": the picker of the open ones.
    renderModeSet: 'Set render mode',
    renderModeClear: 'Clear render mode',
    domModeEnable: 'Turn on DOM mode',
    domModeDisable: 'Turn off DOM mode',
    domModeToggle: 'Toggle DOM mode',
    renderFailed: 'Could not display this slot — you can clear or close it from the right-click menu.',
    scrollToBottom: 'Scroll to bottom',
    // A slot kind this build does not know — the screen draws only an icon; this text is its name and tooltip.
    foreignContent: 'Unknown content',
    // ADR-0428: `libraryTitle` names a library slot (its region, top-line root and the New content › Library row); the other three are the agent
    //   preset slot's stand-in panel until its screen is built — the slot's name, then one line.
    libraryTitle: 'Library {number}',
    presetsTitle: 'Presets - {agent}',
    presetsAgentUnknown: 'Agent',
  },
  window: {
    create: 'New window',
    close: 'Close window',
    minimize: 'Minimize window',
    maximize: 'Maximize window',
    unmaximize: 'Restore window size',
    raise: 'Bring window to front',
    hideAll: 'Hide all windows',
    showAll: 'Show all windows',
    // VS Code "Toggle Full Screen".
    toggleFullScreen: 'Toggle full screen',
    // VS Code and Chrome: "Zoom In", "Zoom Out"; VS Code "Reset Zoom".
    zoomIn: 'Zoom in',
    zoomOut: 'Zoom out',
    zoomReset: 'Reset zoom',
    // The button of the box after a zoom; Chrome's word.
    zoomResetButton: 'Reset',
    // Accessible names and tooltips of the title-bar window buttons — kept apart from the command
    //   titles above (the words of the Windows caption buttons).
    captionMinimize: 'Minimize',
    captionMaximize: 'Maximize',
    captionRestore: 'Restore down',
    captionHideAll: 'Hide all windows',
    captionClose: 'Close window',
    // ADR-0102: surfaces the final failure after the bounded boot pull (list_tabs) retries run out (never stuck on loading silently).
    loadFailed: 'Could not load the window (label: {label}). Check the backend connection.',
    renderFailed: 'An error occurred while drawing the screen.',
    redraw: 'Redraw',
    reload: 'Reload',
  },
  agent: {
    spawn: 'Create agent (spawn)',
    create: 'Create agent', // ADR-0078: create-submenu container label; the value is reused
    createTerminal: 'Claude Code terminal', // Always created in Terminal render mode (xterm PTY) (ADR-0078).
    createJson: 'Claude Code JSON', // Always created in StreamJson render mode (chat over ACP → RichSlot) (ADR-0078).
    createCodex: 'Codex terminal', // Always created in Terminal output mode (interactive TUI).
    createCodexJson: 'Codex JSON', // Always created in StreamJson output mode (chat over ACP).
    spawnInto: 'Spawn + place',
    kill: 'Stop agent',
    monitor: 'Monitor agent',
    connecting: 'Connecting to agent…', // Only for a slot that has not received the roster and profile list yet.
    // The list arrived but has no profile with that id (deleted in the tree). Distinct from `connecting`:
    //   that one means "coming soon", this one "nothing will come".
    noTarget: 'No target',
    monitoringLabel: 'Agent monitoring — assign a running agent to this slot',
    monitoringSearch: 'Search agents (name, path)',
    noCandidates: 'No results', // Running agents exist but the search misses.
    noRunning: 'No running agents — create or activate one in the tree.',
    terminatedPlaceholder: 'Agent stopped', // Chat input only — does not reuse the slot-unavailable veil text (SlotUnavailableVeil).
    inputPlaceholder: 'Type a message (Enter to send · Shift+Enter for a new line)',
    // Only for the centered input of the empty state (ADR-0145). The bottom input keeps `inputPlaceholder` — do not merge the
    //   two keys, the Enter/Shift+Enter hint must not disappear (user-specified wording).
    emptyInputPlaceholder: 'Type a message',
    treeLabel: 'Agent tree',
    emptyList: 'No agents — right-click to create one.',
    rowActivate: 'Activate (spawn)', // Reserved row.
    rowCancelReserved: 'Delete', // Reserved row.
    rowOpen: 'Open', // Running row.
    rowKill: 'Stop', // Running row.
    rowRename: 'Rename', // Running/reserved row (ADR-0061).
    rowRestart: 'Restart (coming soon)', // Disabled — no backend command yet.
    // The question before a delete; its button is `rowCancelReserved`.
    deleteTitle: 'Delete “{name}”?',
    deleteBody: 'This cannot be undone.',
    deleteBodyWithChildren: 'This cannot be undone. The agents under it are not deleted; they move up one level.',
    // ADR-0576: the question before a stop, while the agent works; its button is `rowKill`.
    stopTitle: 'Stop “{name}”?',
    stopBody: 'Its current work and running commands will stop.',
    stopReplaced: 'It was started again meanwhile, so it was not stopped.', // The agent the question was about is not the one there now.
    doubleClickToActivate: 'Double-click to activate (spawn).', // Reserved-row title hint.
    // Row glyph (spinning) while waiting for the answer — hover text and accessible name. Reading the optimistic `Running`
    //   aloud would bring back by sound the lie removed from the screen, so this span replaces the status word.
    glyphPending: 'In progress…',
    // ── Last failure (ADR-0172 decision 5 table — one text and one suggested action per kind) ────────────
    // Do not hard-code these texts in components (ADR-0173 §impact): the only reader of these keys is
    //   `src/components/agent/failureKinds.ts`, and the screen takes the text from that table.
    failureNoConversation: 'No conversation to resume',
    failureNoConversationAction: 'Start a new conversation',
    failureSpawn: 'Could not start the agent',
    failureSpawnAction: 'Try again',
    failureEarlyExit: 'Exited right after resuming',
    failureEarlyExitAction: 'Try again',
    failureOther: 'Activation failed',
    failureOtherAction: 'Try again',
    failureRuntime: 'Could not prepare the agent runtime', // ADR-0475 — a preparing launch failed; the record carries a reason text.
    failureRuntimeAction: 'Start it again',
    // One-line form (text + suggested action) shared by the tree hover and the slot's exit screen.
    failureLine: '{reason}. {action}.',
    // The line when the record carries a reason text (`last_failure_reason`) — no action is added: the daemon's reason already ends with what to do.
    failureLineDetail: '{reason}: {detail}',
    // Inline messages for AgentList action failures — one distinct key per action; do not collapse them.
    activateFailed: 'Activation failed: {err}',
    openFailed: 'Open failed: {err}',
    openFailedNoSlot: 'Open failed: no active view or focused slot.', // Text distinct from openFailed.
    openFailedNoEmptySlot: 'Open failed: no empty slot — clear a slot or split a new one.', // Never clobbers a control or another agent's slot.
    killFailed: 'Stop failed: {err}',
    cancelReservedFailed: 'Delete failed: {err}', // Same word as rowCancelReserved.
    renameFailed: 'Rename failed: {err}', // ADR-0061.
    reparentFailed: 'Move failed: {err}', // ADR-0072 tree hierarchy — drag to reparent.
    // The same actions when the answer was lost — the action may have been applied; the profile list is re-read (as `agentTree.duplicateMayFinish`).
    activateMayFinish: 'Activation may still finish — check the tree.',
    killMayFinish: 'Stop may still finish — check the tree.',
    cancelReservedMayFinish: 'Delete may still finish — check the tree.',
    renameMayFinish: 'Rename may still finish — check the tree.',
    reparentMayFinish: 'Move may still finish — check the tree.',
    rename: 'Rename agent', // LLM control — RenameProfile.
    cancelQueuedInput: 'Remove queued input from the list', // ADR-0231 — the same command as the list ✕.
    interrupt: 'Interrupt response',
  },
  // Reference graph slot (ADR-0428).
  referenceGraph: {
    title: 'Reference graph',
    toolbar: 'Reference graph tools',
    search: 'Search by name',
    searchPlaceholder: 'Search…',
    // Type toggles — also the colour legend and each node's type tag.
    kindAgent: 'Agent',
    kindPreset: 'Preset',
    kindInstruction: 'Instructions',
    kindSkill: 'Skill',
    kindHook: 'Hook',
    kindSettings: 'Settings',
    kindFolder: 'Folder',
    kindMissing: 'Missing',
    kindUnknown: 'Unknown',
    unused: 'Unused', // Toggle: show items nothing refers to.
    refresh: 'Refresh', // Re-reads the library from disk (library.refresh).
    fit: 'Fit',
    focusChip: 'Focus: {name}',
    exitFocus: 'Exit focus',
    loading: 'Loading…',
    empty: 'The graph is empty.',
    loadFailed: 'Could not load the reference graph: {err}',
    refreshFailed: 'Refresh failed: {err}',
    minimap: 'Graph overview',
    // React Flow's screen-reader descriptions (its `ariaLabelConfig`). The node's names the default keys on a focused node
    //   (`commands/referenceGraphCommands.ts`); the edge's is React Flow's own default wording (no edge takes the focus here).
    nodeDescription: 'Press enter to select a node. Press space or shift+enter to show only that node and what it is linked to.',
    edgeDescription: 'Press enter or space to select an edge. You can then press delete to remove it or escape to cancel.',
    mountMissing: 'Mount missing',
    mountUnreadable: 'Mount unreadable',
    mountUnavailable: 'Mount unavailable', // A mount state word this build does not know.
    nodeLabel: '{kind}: {name}',
    nodeLabelProblem: '{kind}: {name} (has a problem)',
    tipPath: 'Path: {path}',
    tipProblem: 'Problem: {code}',
    tipEdgeProblem: '{code} → {target}',
    tipBuiltin: 'Built in',
    tipUnused: 'Unused',
    tipMore: '+{count} more', // Tooltip problem lines past the cap.
    showCommand: 'Show in reference graph', // Title of the command referenceGraph.show (LLM path; command list).
    activateNodeCommand: 'Select graph node', // Title of referenceGraph.activateNode — a key on a focused node, as a click.
    focusNodeCommand: 'Focus graph node', // Title of referenceGraph.focusNode — a key on a focused node, as a double-click.
  },
  /**
   * Usage-limit slot. The daemon and the wire carry only status codes and numbers; the text is
   * made here.
   *
   * `{upstream}` and `{kind}` receive the upstream original text and classification word untranslated (R31) — interpolation does
   *   not rescan substituted values, so a `{…}` inside the original text stays literal.
   */
  usage: {
    vendorClaude: 'Claude',
    vendorCodex: 'Codex',
    windowFiveHour: '5-hour',
    windowWeekly: 'Weekly',
    stateNotInstalled: 'Not installed',
    stateNeedsLogin: 'Sign-in required',
    // Do not assert the cause — the causes include a login token without profile scope, so saying only
    //   "logged out" or "account without limits" would mislead that user.
    stateUnavailable: 'Limit information is unavailable for this account',
    stateFailed: 'Could not fetch',
    stateRejected: 'Rejected — retry in {duration}',
    // Frames of the status sentence — how the detail is attached. `AfterWait` is only for the rejection, whose head already
    //   carries the wait time after "—".
    sourceResponse: 'Response',
    sourceError: 'Error', // Not installed — the original text may be an execution error, not the vendor's response.
    withUpstream: '{status} — {source}: {upstream}',
    withUpstreamCode: '{status} — {source} ({code}): {upstream}',
    withUpstreamAfterWait: '{status} · {source}: {upstream}',
    withUpstreamCodeAfterWait: '{status} · {source} ({code}): {upstream}',
    withKind: '{status} ({kind})',
    withKindCode: '{status} ({kind} · {code})',
    withNextAttempt: '{sentence} · next try at {time}',
    statusLine: '{vendor}: {sentence}',
    resetWaiting: 'Reset — waiting for update',
    resetWaitingShort: 'Reset', // Only for the width step where only numbers remain.
    resetClock: 'Resets at {time}', // Name of the reset time (tooltip, assistive technology) — the visible spot shows an hourglass instead of a word.
    resetDateTime: '{month}/{day} {time}', // A reset time that is not today — date only, no weekday.
    resetIn: '(in {duration})', // Remaining time after the reset time in the popup.
    durationMinutes: '{minutes}m',
    durationHours: '{hours}h',
    durationHoursMinutes: '{hours}h {minutes}m',
    durationDays: '{days}d',
    durationDaysHours: '{days}d {hours}h',
    ageJustNow: 'Just now',
    ageMinutes: '{minutes}m ago',
    ageHours: '{hours}h ago',
    ageDays: '{days}d ago',
    stale: 'No new value for more than {minutes} minutes',
    refreshing: 'Refreshing',
    refreshAll: 'Refresh usage', // Name of the small ⟳ and the `usageSlot.refresh` title.
    refreshVendor: 'Refresh {vendor} usage', // The ⟳ in the popup's vendor head.
    plan: 'Plan: {plan}',
    headSeparator: '·', // Between the plan and the age in the popup's vendor head.
    link: 'Usage page ↗',
    linkTitle: 'Opens the {vendor} usage settings page in the browser — {url}',
    meterLabel: '{vendor} {window} limit remaining',
    meterValueText: '{pct}% left',
    // Accessible name of the summary button — read briefly instead of the bars and badges inside (a button's children are
    //   flattened for assistive technology).
    a11yWindow: '{window} {value}',
    a11yNoValue: 'No value',
    a11yVendor: '{vendor}: {first}, {second}',
    a11yVendorStatus: '{vendor}: {first}, {second} ({status})',
    a11yStatusRefreshing: '{status}, {refreshing}',
    a11yTwoVendors: '{first} · {second}',
    popupLabel: 'Usage details',
    hint: 'Click to choose what to show',
    showOnSlot: 'Show on slot:', // Head of the show-toggle row at the bottom of the popup.
    showVendor: 'Show {vendor}', // `usageSlot.toggle*` titles.
  },
  /**
   * Structured (chat) slot strings — the rendered text and that slot's command titles.
   *
   * Do not put protocol words here — event names, backend status strings and JSON are not shown on screen
   *   (`docs/process/S21-codex-backend/trd-phase2a.md` §6-2). Values state only facts the user reads.
   */
  chat: {
    // The three turn endings are different facts — do not merge them into one key. An interruption is not a failure, and
    //   unknown means "we could not read the ending", not "it failed".
    turnFailed: 'The response failed.',
    turnInterrupted: 'The response was interrupted.',
    turnUnknown: 'The response ended — the reason is unknown.',
    // ADR-0244: the interrupt was sent and the end of the turn is awaited — it does not mean it stopped (turnInterrupted says that).
    interrupting: 'Interrupting…',
    // An event this shell does not know arrived. The direction is one-way, so the cause can be stated — unknown vocabulary
    //   comes from the daemon, so the side that lags is always the shell.
    unsupportedEvent: 'Signals that cannot be displayed: {count} — the app may be older than the daemon.',
    // Queued input list (ADR-0231). The ✕ text is the same for both backends and every item — whether the text is withdrawn
    //   is decided by the backend, so no warning is added ("discarded" would be wrong for a handed-over codex item — user 2026-09-26).
    queuedRemove: 'Remove from list',
    queuedMore: '+{count} more',
    queuedListLabel: 'Inputs waiting to be sent', // Off-screen name (aria-label) — the list has no header line.
    sendCommand: 'Send message', // Title of chat.send — a key in the chat input.
    thought: 'Thought', // Head of a collapsed reasoning row.
    toolGroupSetExpanded: 'Expand or collapse tool group',
    toolGroupSearch: 'Search {count}',
    toolGroupRead: 'Read {count}',
    toolGroupList: 'List {count}',
    toolGroupEdit: 'Edit {count}',
    toolGroupCommand: 'Command {count}',
    toolGroupWeb: 'Web {count}',
    toolGroupAgent: 'Agent {count}',
    toolGroupMcp: 'MCP {count}',
    toolGroupOther: 'Other {count}',
    toolGroupErrors: 'Errors {count}',
    // ADR-0241: declines are kept apart from errors — a call that was not run and a call that failed are different facts.
    toolGroupDeclined: 'Declined {count}',
    // ADR-0263: progressive form of a running group's head — when it ends this drops out and only the per-kind counts remain.
    toolGroupRunning: 'Running…',
    toolDeclined: 'Declined', // Badge — shared by both endings (Refused · Declined).
    // ADR-0241: the reason differs by ending. Refused = a call attributed to the dashboard's refusal · Declined = a refusal not
    //   attributed to us (the backend's own refusal, or a file change rejected because it was restored or superseded). Do not put
    //   a backend name in the Declined text — frontend strings are backend-neutral (ADR-0004). When T-43 makes claude results
    //   end this way, they use this text too.
    toolRefusedReason: 'Not run because the dashboard did not handle the approval request',
    toolDeclinedReason: 'Not run',
    errorTitle: 'Error', // Head of an error row.
    toolErrorBadge: 'Error', // Badge of a tool call that failed.
    toolInput: 'In', // Caption over a tool call's arguments.
    toolOutput: 'Out', // Caption over a tool call's result.
    toolNoArgs: 'arguments', // Stands in for the argument hint when there is none.
    wait: 'Wait', // ADR-0372: stays English in `ko.ts`. The wait indicator above the input.
    // The chat view shows this for the dropped-output placeholder (`PLACEHOLDER_ERROR_MESSAGE` in `src/api/wsFrame.ts`).
    droppedOutput: 'This output could not be delivered.',
  },
  // A chat slot whose agent waits for its runtime adapter (ADR-0475) — `src/components/slot/RuntimePanels.tsx`.
  runtime: {
    preparing: 'Preparing the agent runtime',
    // The runtime store's state words (`RuntimeState`); `stateUnknown` = no reading of this adapter yet.
    stateUnknown: 'Checking…',
    stateUnavailable: 'Unavailable',
    stateQueued: 'Waiting to download',
    stateDownloading: 'Downloading',
    stateVerifying: 'Verifying',
    stateUnpacking: 'Unpacking',
    stateInstalling: 'Installing',
    stateReady: 'Installed — starting the agent',
    stateOverride: 'Local copy found — starting the agent',
    stateFailed: 'Failed',
    progress: '{done} of {total} MB',
    progressNoTotal: '{done} MB',
    start: 'Start again', // The failure panel's button — the same activation as double-clicking the reserved node.
    startFailed: 'Start failed: {err}',
  },
  /**
   * The "Restore?" modal after an abnormal exit and the state-file notices. What the sentences claim
   * rests on the shell's contract (the docs of `src-tauri/bindings/CrashCopyStatus.ts` · `RestoreStatusView.ts` ·
   * `StateFileStatus.ts`) — change these together when that contract changes.
   */
  restore: {
    title: 'Restore previous session?',
    intro: 'The previous session did not end normally and was saved.',
    savedAt: 'Saved at',
    windows: 'Windows',
    tabs: 'Tabs',
    count: '{count}',
    accept: 'Restore session',
    reject: 'Start new session',
    rejectWarning: 'Choosing "Start new session" deletes the saved session and closes the terminals running in it. This cannot be undone.',
    // `durable:false` — this run saves nothing, so rejecting cannot delete the copy. There are several causes (`state.json`
    //   unreadable · a `state.json` saved by a newer version · the copy could not be made), so no file name is given.
    rejectWarningNotSaving:
      'This session is not being saved. Choosing "Start new session" keeps the saved session, and you will be asked again the next time the app starts.',
    accepting: 'Restoring…', // The pressed answer's button once it has waited a second (settings-ui-conventions rule 6).
    rejecting: 'Starting…',
    // Error kinds are not told apart — the shell's error string is not a contract that carries the kind.
    answerFailed: 'Could not apply your choice. Try again in a moment.',
    stateFileUnreadable:
      'Could not read the session file (state.json), so the app started a new session. This session is not being saved; the file is read again the next time the app starts.',
    // ADR-0291: a file written by a newer build is neither copied aside nor overwritten — it is a guard, so this run does not save (`saves:false`).
    stateFileNewer:
      'The session file (state.json) was saved by a newer version of this app, so the app started a new session. This session is not being saved, and the file is left as is.',
    // An "unusable file" is not only damage — an unknown format, exceeding the size limit and so on count too. Do not name one cause.
    //   A file saved by a newer version does not come this way (`stateFileNewer`).
    stateFileCorruptCopiedAside:
      'The session file (state.json) is unusable (damaged, unknown format or similar), so the app started a new session. The original file contents were kept in state.json.corrupt in the same folder.',
    // Do not call the `.corrupt` of this case this run's backup — a file with that name was made by an earlier run.
    stateFileCorruptNotCopied:
      'The session file (state.json) is unusable (damaged, unknown format or similar), so the app started a new session. The original file could not be kept aside. A state.json.corrupt in the same folder was left by an earlier session and is not a backup of this file.',
    // Guard ii (`saves:false` · `state_file:'ok'`). There are several causes (write failure · the copy is unreadable · a newer
    //   build's copy is in place), so do not name one. "Asked again" = this run does not touch `state.json`, so it stays
    //   without a clean-exit mark and the next boot judges it again.
    stateFileNotSaving:
      'The previous session, which did not end normally, could not be kept aside, so this session is not being saved. You will be asked again the next time the app starts.',
    dismissNotice: 'Dismiss session notice',
  },
  // The connection bands, their "Reconnect" and the LLM command titles (ADR-0356 · ADR-0395 · ADR-0399).
  connection: {
    head: 'Could not connect to the daemon.',
    refusedCause: 'The daemon refused authentication from this app.',
    versionCause: 'The running daemon is a different version from this app. Stop the daemon, then reconnect.',
    // ADR-0395: the daemon's listener runs under another Windows account (the app sent nothing), or its account could not be read.
    otherAccountCause:
      'This daemon belongs to another Windows account — use a separate data folder for each account.',
    accountUnverifiedCause:
      "Could not verify the daemon's account — run the app and Engram the same way, both elevated or both not.",
    // ADR-0399: the last start was refused before a spawn — the data folder's drive cannot keep owner-only files, or its properties
    //   could not be read. Both name the fix; the data folder is found from the exe at start, so the whole folder moves.
    unprotectedVolumeCause:
      'The Engram folder is on a drive that cannot keep file permissions (FAT or exFAT). Exit Engram, move the Engram folder (for a portable copy, the whole folder with the exe) to an NTFS drive, then start it again.',
    volumeUnreadableCause:
      'Could not read the properties of the drive the Engram folder is on. Exit Engram, move the Engram folder (for a portable copy, the whole folder with the exe) to an NTFS drive, then start it again.',
    reconnect: 'Reconnect',
    reconnecting: 'Reconnecting…',
    dismiss: 'Dismiss notice',
    statusCmd: 'Connection status',
    reconnectCmd: 'Reconnect',
  },
  // The keymap (ADR-0505): the key-run failure band, the keybindings-file band and the window-only keymap command titles. What the
  //   file sentences claim rests on the shell's contract (`src-tauri/bindings/KeybindingsFile.ts` · `KeybindingsSnapshot.ts`).
  // Wording: VS Code (keybindings editor; settings sync "reduce the size") · Microsoft Style Guide ("keyboard shortcut").
  keybindings: {
    popupClose: 'Close popup',
    renameCommit: 'Confirm rename',
    renameCancel: 'Cancel rename',
    listCommand: 'List keyboard shortcuts',
    setCommand: 'Set keyboard shortcut',
    resetCommand: 'Reset keyboard shortcuts',
    keyRunFailed: 'Shortcut {key} ({command}) failed: {error}',
    keyRunMayFinish: 'Shortcut {key} ({command}) may still finish — check before trying again.', // Its answer was lost.
    dismissKeyRunFailed: 'Dismiss shortcut notice',
    rowsSkipped:
      'Some entries in keybindings.json were not applied ({count}). Ask an agent to check them with keybindings.list.',
    fileNewer:
      'keybindings.json was saved by a newer version of this app, so your shortcut changes are not applied. The file is left as is.',
    // The file state `unusable` is not only damage — do not name one cause.
    fileUnusable:
      'keybindings.json is unusable (damaged, unknown format or similar), so your shortcut changes are not applied. The next shortcut change made in the app saves a backup copy of the file.',
    fileOversized:
      'keybindings.json is over the size limit, so your shortcut changes are not applied. Reduce the file size or delete the file.',
    fileUnreadable: 'Could not read keybindings.json. Shortcut changes read from it earlier in this session stay applied.',
    dismissFileNotice: 'Dismiss keyboard shortcuts notice',
  },
  /** Native OS dialog titles — user-visible text outside the webview. */
  dialog: {
    pickAgentCwd: 'Select agent working directory',
  },
  common: {
    emptySlot: '- Empty -',
    defaultTabName: 'View {index}', // Interpolation seed.
    // Repeated-placeholder seed — the same token twice. Pins global replacement (index.test.ts). ADR-0069.
    duplicatePreview: '{name} / {name}',
    viewLoading: 'Loading view…',
    // Off-screen name (aria-label) of LoadingPanel — not visible text.
    loading: 'Loading…',
    emptyResult: '(empty result)',
    copied: 'Copied',
    copy: 'Copy',
    codeCopy: 'Copy code',
    copyFailed: 'Could not copy', // In place of `copied`, worded like `pcLink.copyFailed`.
    contentPrivate: 'Content hidden',
    noPath: '(no path)', // Name of a path-derived label when the path is blank (`basename` in `src/util/basename.ts`).
  },
  // ADR-0584: copy and paste in a terminal. The question and its buttons are VS Code's words (`terminalClipboard.ts`).
  terminal: {
    copy: 'Copy',
    copyRefused: 'the clipboard did not take the text', // Reason clause of `keybindings.keyRunFailed` and `commandFailure.failed`.
    paste: 'Paste', // The command and the question's main button.
    pasteTooLarge: 'the text is over the limit of {limit} MB', // As `copyRefused`.
    pasteByShell: 'Paste (by PowerShell)',
    pasteTitle: 'Are you sure you want to paste {count} lines of text into the terminal?',
    pasteAsOneLine: 'Paste as one line',
    // ADR-0603: plain terminals. The names are Microsoft's (Windows Terminal, VS Code); the tab's automatic name has the same (`src-tauri/src/ui_text.rs`).
    powerShell: 'PowerShell',
    commandPrompt: 'Command Prompt',
    openShell: 'Open {shell}', // The command's name where the menu's place does not say it: a failure band, the key settings.
    openTerminals: 'Open terminals…', // The open ones, to show one of them again.
    pickerLabel: 'Open terminals — show one in this slot',
    pickerSearch: 'Search terminals (name, path)',
    noneWithoutSlot: 'All open terminals are shown in a slot already.',
    noneOnPc: 'No terminals are open on the PC.', // A phone's picker.
    // Written into the terminal under its last output, in Windows Terminal's words.
    ended: '[process exited]',
    endedWithCode: '[process exited with code {code} ({hex})]',
    enterRestarts: 'Press Enter to restart.',
    // The question before a close. GNOME Terminal: "Close this terminal?"; for several, VS Code: "… the {0} active terminal sessions?".
    closeTitle: 'Close the terminal?',
    closeBody: 'The program running in it will be ended.',
    closeManyTitle: 'Close {count} terminals?',
    closeManyBody: 'The programs running in them will be ended.',
    close: 'Close',
  },
  // ADR-0493: the shared confirmation dialog (`components/ui/ConfirmDialog.tsx`).
  confirm: {
    cancel: 'Cancel',
    // Replaces Cancel while the confirmed act waits — the act goes on.
    close: 'Close',
    doNotAskAgain: 'Do not ask me again',
    hideFailed: "Could not save 'Do not ask me again' ({error}). Uncheck it to continue without saving.",
  },
  // ADR-0462: the settings slot and its tab list.
  settings: {
    open: 'Open settings',
    title: 'Settings',
    tabGeneral: 'General',
    tabPcConnection: 'PC connection',
    tabAgents: 'Agents',
    tabShortcuts: 'Shortcuts',
    tabContextMenu: 'Right-click menu',
    comingSoon: 'Coming soon',
    // ADR-0548: the General tab (`slots/settings/general/GeneralTab.tsx`).
    language: 'Language',
    languageLine: 'Used for menus, settings and other text in Engram',
    // ADR-0589: the name is Firefox's ("Default zoom"), the line VS Code's (its setting `window.zoomLevel`), both in Korean too.
    defaultZoom: 'Default zoom',
    defaultZoomLine: 'Adjust the default zoom level for all windows',
    // ADR-0493: the Agents tab (`slots/settings/agents/AgentsTab.tsx`).
    newAgents: 'New agents',
    newAgentPreset: 'Preset attached to new agents',
    confirmations: 'Confirmation dialogs',
    resetHidden: 'Show hidden confirmations again',
    resetHiddenLine: 'Brings back every confirmation hidden with “Do not ask me again”',
    reset: 'Reset',
    noneHidden: 'None hidden',
    resetFailed: 'Could not reset: {error}',
    setFailed: 'Could not change the setting: {error}',
    // ADR-0598: the ✕ of the band of a setting that could not be saved.
    dismissFailed: 'Dismiss settings notice',
  },
  // ADR-0463 · ADR-0506: the PC connection tab of the settings slot. Names, IDs and other text from the daemon or another PC are placed
  //   into these as values only.
  pcLink: {
    switch: 'Connect with other PCs',
    switchLine: 'Exchange mail and agent lists with other PCs',
    // ADR-0573: names both ways, or the switch reads as the local network's own.
    switchHow: 'Connects over your local network or the internet. Once on, choose how under Connection methods.',
    switchHeldBack: 'Correct “{field}” under Connection methods first.',
    switchNotConfirmed: 'Engram has not confirmed “{field}” under Connection methods. Check it there, then turn this on again.',
    switchNameHeldBack: 'Correct “{field}” under This PC first.',
    switchNameNotConfirmed: 'Engram has not confirmed “{field}” under This PC. Check it there, then turn this on again.',
    add: 'Add',
    ignore: 'Ignore',
    thisPc: 'This PC',
    reviewList: 'Review the list…',
    chooseId: 'Choose…',
    makeNewKey: 'Make a new key…',
    name: 'Name',
    nameHint: 'Shown to other PCs as “{name}”',
    id: 'ID',
    idUnreadable: 'This PC’s ID can’t be read.',
    idLoading: 'Loading…',
    otherPcs: 'Other PCs',
    addPc: 'Add PC',
    // A PC row's ⋮ menu.
    edit: 'Edit…',
    copyId: 'Copy ID',
    copyFailed: 'Could not copy the ID.',
    removeItem: 'Remove…',
    editTitle: 'Edit “{name}”',
    noPcs: 'No other PCs added yet.',
    stateConnected: 'Connected',
    stateRequested: 'Connects once {name} has added this PC too',
    stateDisconnected: 'Disconnected',
    lastConnected: 'Last connected {when}',
    pcState: 'Status',
    othersOff: 'They connect when you turn on “Connect with other PCs”.',
    othersNoMethod: 'Turn on a connection method to connect.',
    relayHint: 'If it is on another network, both PCs need Relay server turned on.',
    nearby: 'PCs nearby',
    nearbyOff: 'Turn on “Local network” to find PCs nearby.',
    nearbyNone: 'No PCs found nearby.',
    nearbySwitchOff: 'Turn on “Connect with other PCs” to find PCs nearby.',
    nearbyBlocked: 'Can’t look for nearby PCs right now.',
    nearbyLineShort: 'On the local network',
    nearbyLine: 'On the local network · ID ends in {end}',
    knocks: 'PCs asking to connect',
    knocksOff: 'Turn on “Connect with other PCs” to add them.',
    knockLineShort: 'Asked to connect {when}',
    knockLine: 'Asked to connect {when} · ID ends in {end}',
    methods: 'Connection methods',
    methodLan: 'Local network',
    methodRelay: 'Relay server',
    methodDirect: 'External direct connection',
    methodLookup: 'Address lookup server',
    serverAddress: 'Server address',
    helperDefault: 'Default server',
    serverHelp: 'Leave empty to use n0’s public servers. If you run your own, enter its address (https://…).',
    port: 'This PC’s port',
    portHelp: 'On the other PC, enter this PC’s public IP and port in Address when adding this PC. Example: 203.0.113.5:{port}',
    descLan: 'Finds PCs on the same Wi-Fi or wired network. Other devices there can see this PC’s name, ID and local address.',
    descRelay: 'Connects to PCs on other networks too. The server’s operator can see the ID and IP.',
    relayNeeded: 'Needed when the other PC or phone is on another network.',
    descDirect: 'Connects over the internet without a server. Needs UDP port forwarding on the router.',
    descLookup: 'You can normally leave this off. If two PCs use different relay servers, turn it on for both.',
    descLookupExposes: 'The server gets this PC’s ID and relay address, and its operator can see its IP address.',
    methodsNote: 'Changes reconnect this PC.',
    methodsOff: 'Turn on “Connect with other PCs” or “Allow phones to connect” to change these.',
    newKey: 'Make a new ID key',
    newKeyButton: 'Make…',
    newKeyLine: 'Every other PC must add this PC again',
    newKeyTitle: 'Make a new ID key?',
    newKeyBody: 'This PC’s ID changes. Every other PC must remove the old ID and add this PC again.',
    newKeyConfirm: 'Make a new key',
    tryAgain: 'Try again',
    // The add and edit dialogs.
    idHint: 'On the other PC, copy the ID from Settings › PC connection › This PC.',
    nameHelp: 'Used in the list and in mail addresses (agent@{name}).',
    addressOptional: 'Address (optional)',
    addressHelp: 'Leave empty to find it automatically. To use External direct connection, enter the other PC’s public IP and port.',
    addressOff: 'Turn on “External direct connection” to use an address.',
    addressInUse: 'In use now: {address}',
    addressFound: 'In use now: {address} (found automatically)',
    route: 'Connection',
    routeDirect: 'Direct',
    routeRelay: 'Through a relay server',
    close: 'Close',
    connectingTitle: 'Connecting to {name}…',
    connectingBody: '{name} must add this PC too before they connect.',
    // Takes back the PC the dialog has just added.
    cancelAdd: 'Cancel adding',
    badId: 'That is not a valid ID. Paste all 64 characters.',
    ownId: 'That ID belongs to this PC.',
    alreadyAdded: 'A PC with that ID is already added.',
    // A typed PC name the daemon's rule refuses (`pcName.ts`).
    nameTooLong: 'That name is too long. Use a shorter name.',
    nameCharacters: 'A PC name cannot contain spaces, @ or invisible characters.',
    noResponseTitle: 'Could not connect to {name}',
    noResponse: 'Check that the other PC is turned on and the ID is correct. It stays in the list.',
    removeTitle: 'Remove “{name}”?',
    removeBody: 'It will no longer connect to this PC. To connect again, add it again.',
    removeNotSaved: 'Could not save the removal. The PC may be listed again after the daemon restarts.',
    staysListed: 'The PC stays in the list.',
    alreadyRemoved: 'The PC was already removed.',
    noEntry: 'The PC was added, but this dialog cannot cancel it. Remove it from the list if you did not mean to add it.',
    // ADR-0548 decision 4: the in-page leave prompt (`slots/settings/LeavePrompt.tsx`) — Chrome's words for a page with unsent input.
    leaveTitle: 'Leave settings?',
    leaveBody: 'Changes you made may not be saved.',
    leave: 'Leave',
    savingChanges: 'Saving changes…',
    andMore: 'and {count} more',
    readFailedStale: 'Could not read the latest state. What shows here may be out of date.',
    // ADR-0468 · ADR-0549: main's approval popup — the question's own words are the daemon's.
    moreWaiting: '{count} more waiting',
    details: 'Details',
    // A button's label once it has waited for Engram for a second (`components/ui/daemonWait.tsx`).
    saving: 'Saving…',
    adding: 'Adding…',
    ignoring: 'Ignoring…',
    retrying: 'Retrying…',
    cancelling: 'Cancelling…',
    removing: 'Removing…',
    allowing: 'Allowing…',
    denying: 'Denying…',
    makingNewKey: 'Making a new key…',
    adopting: 'Switching to the old ID…',
    accepting: 'Accepting…',
    startingFresh: 'Making a new ID…',
    // When Engram did not answer a control in time — the second sentence says what may have happened.
    noAnswerMethods: 'Engram did not answer in time. The changes may have been saved.',
    noAnswerChange: 'Engram did not answer in time. The change may or may not have been made — check the list.',
    noAnswerName: 'Engram did not answer in time. The name may have been changed.',
    noAnswerSwitch: 'Engram did not answer in time. The setting may have been changed.',
    noAnswerIgnore: 'Engram did not answer in time. The PC may have been ignored.',
    noAnswerAnswer: 'Engram did not answer in time. Your answer may have been recorded.',
    noAnswerNewKey: 'Engram did not answer in time. A new ID may have been made — check This PC.',
    // When Engram found nothing left to act on (`NOT_FOUND`) — not a failure.
    noLongerWaiting: 'This request is no longer waiting.',
    ignoreGone: 'That PC is no longer in the list.',
    // ADR-0519: a refused command's line — the head says which action did not happen (by operation), the action what to do (by the
    //   daemon's code and reason); the daemon's detail follows as the cause (`refusalLine` in `pcLink/peerUi.tsx`).
    refusedAdd: 'Couldn’t add the PC.',
    refusedRedial: 'Couldn’t try again.',
    refusedAddCancel: 'Couldn’t cancel adding the PC.',
    refusedRename: 'Couldn’t rename the PC. Nothing was changed.',
    refusedSetAddress: 'Couldn’t change the address.',
    refusedSetAddressAfterRename: 'The name was saved, but the address couldn’t be changed.',
    refusedRemove: 'Couldn’t remove the PC.',
    refusedSetting: 'Couldn’t change the setting.',
    refusedAnswer: 'Couldn’t send your answer.',
    refusedIgnore: 'Couldn’t ignore the PC.',
    refusedNewKey: 'Couldn’t make a new ID key.',
    refusedOther: 'Couldn’t finish that.',
    refusedAppliedFailed: 'Your approval was recorded, but the change couldn’t be applied.',
    reaskedAsked: 'Nothing was changed — this request would now do something else, so it was asked again.',
    reaskedPending: 'Nothing was changed — the same change is already waiting as another request.',
    reaskedNotAsked: 'Nothing was changed — this request would now do something else, and it couldn’t be asked again.',
    questionChanged: 'The question changed before your answer arrived, so nothing was done. Read it again.',
    refusalLinkOff: 'Turn on “Connect with other PCs”, or a connection method if it is on, then try again.',
    refusalLinkDown: 'PC connection isn’t running right now.',
    refusalCheckValue: 'Check the value and try again.',
    refusalNotListed: 'It’s no longer in the list.',
    refusalTryAgain: 'Try again.',
    // ADR-0586 decision 4: refusals whose reason the daemon types, in the page's own words.
    badServer: 'Enter a server address such as https://relay.example.com or http://192.168.0.10:3340, or leave it empty to use the public server.',
    badPort: 'Enter a port number from 1 to 65535.',
    badAddress: 'Enter an IP address and port, for example 203.0.113.5:47120.',
    nameTaken: 'Another PC in the list has this name.',
    listNotWritable: 'The list of PCs couldn’t be saved. Try again.',
    linkBusy: 'The connection is restarting. Try again in a few seconds.',
    endpointBadServer: 'The {field} address can’t be used. Correct it under Connection methods.',
    endpointPortInUse: 'Another program is using port {port}. Choose another one, or close that program.',
    endpointFailed: 'The connection could not be started.',
    linkStarting: 'The connection is starting.',
  },
  // ADR-0372 · ADR-0491: launch notices and launch-block reasons, made from the daemon's code + args (`src/lib/launchText.ts`).
  //   Notices are complete lines; the block reasons are fragments placed into `blockLine` after what they are about; alone, the first letter is raised (`blockReasonTooltip`).
  launch: {
    andMore: '{list} (+{count} more)',
    mountNotRegistered: 'not registered',
    mountMissing: 'missing',
    mountNotAFolder: 'not a folder',
    instructionsList: 'instructions {names}',
    skillsList: 'skills {names}',
    acpNoSystemPrompt: 'This agent takes no instructions in chat; the instructions were not sent.',
    acpInstructionsDeferred: "Changed instructions take effect at the agent's next compaction, not in this reopened session.",
    acpResumedWithoutHistory: 'The agent reopened the conversation without its history; earlier messages are not shown.',
    codexTerminalOmitted: 'Codex terminal mode does not support preset instructions and skills.',
    codexTerminalOmittedNotApplied: 'Codex terminal mode does not support preset instructions and skills. Not applied: {items}',
    codexTerminalFolderOmitted: 'Codex terminal mode does not support folder entries. Folder not applied: {folder}',
    codexTerminalFolderOmittedItems: 'Codex terminal mode does not support folder entries. Folder not applied: {folder} ({items})',
    codexSameNameSkills: 'Skills named {name} exist in several places, so calling ${name} in codex selects none of them: {paths}',
    hooksLeftOffEvent: 'The {event} hooks were left off for codex (codex has no such hook event): {from}',
    hooksLeftOffType: 'One or more {event} hook handlers were left off for codex (codex runs only command handlers from Engram): {from}',
    hooksLeftOffField: 'Some {event} hooks were left off for codex (a field codex reads has the wrong type, or the command is blank): {from}',
    hooksLeftOffMatcher: "One or more {event} hook groups were left off for codex (a group's matcher is not a string): {from}",
    sourceLine: '{source}, line {line}',
    codexRawHooksTrusted: 'Codex runs the hooks these codex settings hold, trusted for this run: {sources}',
    hooksNotListed: 'Codex did not load these hooks for this run, so they do not run: {hooks}',
    hooksUntrusted: 'Codex does not trust these hooks for this run, so they may not run: {hooks}',
    hooksDisabled: 'Codex lists these hooks as turned off, so they do not run: {hooks}',
    hooksForeign: 'Codex trusts session hooks Engram did not write; they can run in this agent: {hooks}',
    hooksUnchecked: 'Could not ask codex which hooks it trusts for this run ({error}); these hooks may not run: {hooks}',
    folderListingPartial: 'Folder {folder} has more than {cap} entries; only some were checked.',
    folderListingSkipped: 'Folder {folder}: skipped unreadable entries: {paths}',
    builtinUnavailable: 'Could not read the built-in item {path}; went on without it. Reason: {why}',
    placeAttached: 'attached to this agent',
    placeListed: 'listed in {preset}',
    placeListedLine: 'listed in {preset}, line {line}',
    missingItemSkipped: 'Not found, left out of this launch: {item} ({place})',
    missingFolderSkipped: 'Folder not found or not a folder, left out of this launch: {folder} ({place})',
    libraryUnavailableSkipped: 'The library mount {mount} cannot be used ({state}).',
    libraryUnavailableSkippedItems: 'The library mount {mount} cannot be used ({state}). Left out of this launch: {items}',
    blockLine: '{subject}: {reason}',
    subjectFolder: 'folder {path}',
    subjectWorkingFolder: 'working folder {path}',
    subjectCommandLine: '{harness} command line',
    subjectLibrary: 'the library',
    subjectMount: 'library mount {mount}',
    subjectLine: '{subject} (line {line})',
    subjectVia: '{subject} (via {via})',
    subjectViaLine: '{subject} (via {via}, line {line})',
    withDetail: '{reason} ({detail})',
    notFound: 'not found',
    folderNotFound: 'folder not found or not a folder',
    workingFolderMissing: 'folder not found',
    workingFolderNotAFolder: 'not a folder',
    folderUnreadable: 'the folder cannot be read',
    yamlSyntax: 'YAML syntax error',
    kindUnknown: 'the kind is not known',
    wrongKind: 'an item of another kind',
    fieldInvalid: 'a field has the wrong shape',
    itemShapeInvalid: 'an entry has the wrong shape',
    itemPathInvalid: 'not a library path',
    presetMultiDocument: 'the preset file holds more than one YAML document',
    presetCycle: 'the preset includes itself',
    harnessTagUnknown: 'unknown harness tag {harness}',
    harnessTagUnknownBare: 'unknown harness tag',
    harnessTagNotAllowed: 'the harness tag {harness} is not allowed here',
    harnessTagNotAllowedBare: 'a harness tag is not allowed here',
    tagKeyRenamed: 'the entry carries its harness tag under the old key {key}',
    tagKeyRenamedBare: 'the entry carries its harness tag under an old key',
    tagKeyFixRename: 'rename the key to harness',
    tagKeyFixRemove: 'remove the key — this list takes no tag',
    agentHarnessUnavailable: 'the agent harness {harness} is unavailable',
    agentHarnessUnavailableBare: 'the agent harness is unavailable',
    folderPathRelative: 'the folder path is not absolute',
    folderPathCliUnsafe: "the agent's command line cannot carry this folder path",
    skillNameInvalid: 'the harness refuses the skill name {name}',
    skillNameInvalidBare: 'the harness refuses the skill name',
    skillNameConflict: 'several skills are named {name}',
    skillNameConflictBare: 'several skills have the same name',
    libraryUnavailable: 'cannot be read',
    pathThroughLink: 'the path goes through a link inside the library',
    libraryReadFailed: 'the file could not be read',
    hookShapeInvalid: 'hooks.json has the wrong shape',
    hookPathUnsafe: "the hook folder's path cannot be put into a command",
    hooksNotLoaded: "this agent's mode does not load hooks",
    codexPassthroughHooks:
      'a pass-through argument sets codex hooks while this launch carries hooks ({arg}); move this hooks line into a hook component or a codex settings asset',
    codexPassthroughHooksBare:
      'a pass-through argument sets codex hooks while this launch carries hooks; move this hooks line into a hook component or a codex settings asset',
    codexHooksUnreadable: 'a codex hooks line Engram cannot read',
    codexHookLineRefused: 'the codex terminal command line cannot carry a hook line',
    codexConfigNotAList: 'the codex settings field is not a list of strings',
    codexConfigLineInvalid: 'a codex settings line is not key=value',
    codexConfigUnsafeChar: 'a codex settings line holds a character the command line cannot carry',
    codexPrimingUnsafeChar: 'the instructions hold a character the codex command line cannot carry: {char}',
    codexPrimingUnsafeCharBare: 'the instructions hold a character the codex command line cannot carry',
    commandLineTooLong: 'the command line is too long ({needed} characters, at most {limit})',
    commandLineTooLongBare: 'the command line is too long',
    codexSkillFileName: 'codex loads a skill only from a file named SKILL.md',
    codexSkillNoFrontMatter: 'codex cannot load this skill: it has no front matter',
    codexSkillFrontMatter: 'codex cannot load this skill: its front matter does not read',
    codexSkillNameTooLong: 'codex cannot load this skill: its name is too long',
    codexSkillDescriptionEmpty: 'codex cannot load this skill: its description is empty',
    codexWorkingFolderUnsafe: 'codex terminal mode cannot start in this working folder',
    blockUnknown: 'refused ({code})',
  },
  // The launch-block window (`src/pages/LaunchBlockedPage.tsx`) — its reasons are `launch.*` lines.
  launchBlocked: {
    title: 'Launch blocked',
    close: 'Close',
    readFailed: 'Could not read why the launch was blocked.',
  },
  // ADR-0394: the PC link's words (the PC connection tab, its dialogs and main's approval popup). Names, IDs and other text that come from
  //   the daemon or an agent are placed into these as values only.
  peers: {
    refresh: 'Refresh',
    loading: 'Loading the PC list…',
    readFailed: 'Could not read the PC list.',
    copy: 'Copy',
    copied: 'Copied',
    copyFailed: 'Could not copy',
    onlineRefused: 'Waiting to be added',
    onlineVersionMismatch: 'Version mismatch',
    onlineDuplicateIdentity: 'Duplicate identity',
    onlineEndpointError: 'Connection error',
    onlineUnknown: 'Unknown state ({word})',
    add: 'Add PC',
    save: 'Save',
    cancel: 'Cancel',
    rename: 'Rename',
    editAddress: 'Edit address',
    remove: 'Remove',
    askedBy: 'Requested by agent {id}… (name: {name})',
    askedByNoName: 'Requested by agent {id}…',
    askedBySystem: 'Requested by Engram',
    origin: 'after mail from {pc}',
    kindAdd: 'Add PC',
    kindSetNetwork: 'Change the network settings',
    kindRegenerateKey: 'Make a new ID key',
    kindRename: 'Rename a PC',
    kindAcceptList: 'Accept the PC list as it is now',
    kindAdopt: 'Keep using an old ID of this account',
    kindUnknown: 'Request ({word})',
    approve: 'Allow',
    deny: 'Deny',
    acceptList: 'Accept',
    notNow: 'Later',
    notThisRun: 'Not this run',
    adopt: 'Keep using the old ID',
    startFresh: 'Start with a new ID',
    network: 'Network settings',
    regenerate: 'Make a new ID key',
    startFreshConfirm: 'This PC gets a new ID and an empty PC list. The old ID stays as it is. Then add the PCs you want here, and this PC’s new ID on each of them.',
    confirmAgain: 'Click again to confirm',
    regenerated: 'This PC’s ID is now {id}. Remove the old ID on every other PC and add this PC again.',
    // After a fresh start (the daemon answered `id_change: fresh`): the saved identity stays.
    startedFresh: 'This PC’s ID is now {id}. Add the PCs you want to connect to here, then add this PC’s new ID on each of them.',
    networkMoved: 'Applied — these settings had changed since the request and were replaced: {fields}',
    done: 'Done',
    stateNotStarted: 'PC connection has not started yet.',
    stateNoIdentity: 'This PC has no ID yet.',
    stateKeyUnreadable: 'This PC’s ID key cannot be read. With a new key, every other PC must add this PC again.',
    stateKeyTransient: 'This PC’s ID key can’t be read right now. Engram keeps trying.',
    stateAdoptOrFresh: 'An old ID of this account was found. Choose whether to keep using it.',
    stateIdentityInUse: 'Another Engram on this PC and account uses this ID. Engram keeps trying.',
    stateListRefused: 'The PC list can’t be read.',
    stateListRetrying: 'The PC list can’t be read right now. Engram keeps trying.',
    stateListNewer: 'The PC list was written by a newer version of Engram. Update Engram to use it.',
    stateListChangedOutside: 'The PC list was changed outside Engram. Connections stay off until you accept it.',
    stateListCorrupt: 'The PC list is damaged. Connections stay off until you accept a new, empty list.',
    stateUnavailable: 'PC connection can’t be used on this PC.',
    stateOther: 'PC connection state: {word}',
  },
  // ADR-0428: the library screen (step 13 ①). `library` = the slot's frame; each pane adds its keys only to its own block
  //   (`libraryTree` · `libraryMount` · `libraryList` · `libraryDetail`).
  library: {
    back: 'Back',
    forward: 'Forward',
    location: 'Location',
    treeRegion: 'Folders',
    listRegion: 'Items',
    detailRegion: 'Details',
    resizeTree: 'Resize the folder pane',
    resizeDetail: 'Resize the detail pane',
    noSelection: 'Select an item to see details.',
    mountMissing: '(missing)',
    mountUnreadable: '(unreadable)',
    viewReadFailed: 'The library view could not be read: {err}',
  },
  libraryTree: {
    head: '{name} folders',
    addFolder: 'Add folder…',
    refresh: 'Refresh',
    more: 'More',
    showBuiltin: 'Show built-in',
    hideBuiltin: 'Hide built-in',
    restoreDeletedDefaults: 'Restore deleted defaults',
    restoreDeletedSkipped: 'Could not restore {count} deleted defaults ({restored} restored):',
    noFolders: 'No folders added.',
    statusFailed: 'The library could not be read: {err}',
    foldersFailed: 'The folders could not be read: {err}',
    failed: 'That did not work: {err}',
    refreshErrors: 'Refresh could not read {count} places.',
    dismiss: 'Dismiss',
  },
  libraryMount: {
    rename: 'Rename…',
    changeFolder: 'Change folder…',
    remove: 'Remove from library',
    pickAddTitle: 'Choose a folder to add to the library',
    pickChangeTitle: 'Choose the new folder for {name}',
    addTitle: 'Add folder',
    addConfirm: 'Add',
    name: 'Name',
    renameTitle: 'Rename {name}',
    renameConfirm: 'Rename',
    removeTitle: "Remove '{name}' from the library?",
    removeBody: 'No files will be deleted.',
    removeConfirm: 'Remove',
    planTitle: "Rename '{from}' to '{to}'?",
    planChanged: 'The library changed in the meantime — this is the new plan.',
    planFiles: 'These preset files will be rewritten to the new name. Each is rewritten whole — comments and quoting are not kept:',
    planGit: '(in a git working tree)',
    planUnread: 'Left as they are, because their folder cannot be read:',
    planUnreadUnknown: 'not read — what in it refers to the old name is unknown',
    planAgents: 'Agents re-pointed: {names}',
    planAlready: '{presets} presets and {agents} agents already point at {to}.',
    renameStopped: 'The rename stopped part-way and the old name stays: {why}',
    nameInvalid: 'Not a usable folder name — it may not hold / or another character a library path forbids, start with a dot, run past 64 characters, or be built-in.',
    nameTaken: 'The name {name} is already used.',
    overlaps: 'This folder overlaps the folder of {mount}.',
    configReadOnly: 'The library settings file is read-only — nothing was changed.',
    rootUnusable: 'This folder cannot be used.',
    unavailable: 'The library is not ready yet — try again.',
    configWriteFailed: 'The library settings could not be saved.',
    notFound: '{mount} is no longer in the library.',
    unusable: '{mount} cannot be read, so its references cannot be rewritten.',
    pathInvalid: 'That folder path cannot be used.',
  },
  libraryList: {
    filter: 'Filter',
    filterRemoveAll: 'Remove all filters',
    search: 'Search',
    indexing: 'Indexing…',
    items: 'Items',
    columnKind: 'Kind',
    columnName: 'Name',
    columnReferences: 'References',
    columnLocation: 'Location',
    kindFolder: 'Folder',
    kindInstruction: 'Instruction',
    kindSkill: 'Skill',
    kindSkillFile: 'Skill file',
    kindHook: 'Hook',
    kindHookFile: 'Hook file',
    kindSettings: 'Settings',
    kindPreset: 'Preset',
    kindUnknown: 'Unknown',
    noDescription: 'No description',
    problem: 'Cannot be read: {reason}',
    top: 'Library',
    empty: 'This folder is empty.',
    emptyFiltered: 'Nothing here matches the filter.',
    noResults: 'No results for "{term}" in {folder}',
    notSearched: '{mount} was not searched {state}',
    readFailed: 'The folder could not be listed: {err}',
    new: 'New',
    // The kinds of "New ▸"; the names they make stay English (PRD R17 · OD4 — `NEW_ITEM_KINDS`).
    newFolder: 'Folder',
    newMarkdown: 'Markdown',
    newSettings: 'Settings',
    newPreset: 'Preset',
    newHooks: 'hooks.json',
    open: 'Open',
    refresh: 'Refresh',
    nameField: 'Name',
    dismiss: 'Dismiss',
    viewFailed: 'The library view could not be changed: {err}',
    openFailed: 'Could not open {name}: {err}',
    refreshFailed: 'Could not refresh: {err}',
    refreshErrors: 'Refresh met {count} errors.',
    createFailed: 'Could not create {name}: {err}',
    rename: 'Rename', // The menu item and the button of its questions (File Explorer, VS Code — from knowledge).
    // Why the menu item is dimmed; behind a link: `launch.pathThroughLink`. No product's wording was found for these two.
    renameInTree: 'Rename this folder in the folder tree',
    renameBuiltin: 'The built-in folder cannot be renamed',
    // File Explorer's warning, without its question (from knowledge); the title over it is `libraryMount.planTitle`.
    extensionBody: 'If you change a file name extension, the file might become unusable.',
    // A rename others refer to. The words are the delete dialog's (PRD R17 and R18) and the plan lines of the S25 TRD, step 11a.
    renameDetach: 'Rename and remove references too',
    referencedBy: '{n} items reference it.',
    referencedByOne: '1 item references it.',
    withoutSkill: 'Without this file, the skill {name} disappears.',
    withoutHook: 'Without this file, the hook {name} disappears.',
    defaultSlotOf: 'Default slot of {n} agents',
    defaultSlotOfOne: 'Default slot of 1 agent',
    newAgentPresetUnset: 'Preset attached to new agents (not set)',
    rolePriming: 'The priming will not load until restored.',
    roleDefaultSettings: 'The default settings will not apply until restored.',
    // A rename that went through, as `presetDrafts.notFollowed` says it of the drafts; a line per file with why goes under it.
    referencesLeft: 'Some references still name the old path:',
    referencesNotRemoved: 'Some references could not be removed:', // The same after `deleteDetach`, in the words of `whyAgentsNotChanged`.
    // Under either, when the daemon stopped at one file: all it left as it was. The words are the app's own.
    presetsNotChanged: 'Presets not changed: {names}',
    agentsNotChanged: 'Agents not changed: {names}',
    settingNotChanged: 'Setting not changed: {setting}',
    renameFailed: 'Could not rename {name}: {err}',
    nameInvalid: 'the name {name} is not valid as a file or folder name', // VS Code (`fileActions.ts`, from knowledge).
    nameTaken: 'the name {name} is already used',
    // As File Explorer words a failure it cannot name: "An unexpected error is keeping you from renaming the file" (from knowledge).
    whyUnexpected: 'an unexpected error occurred',
    notAsked: 'the library was closed before it could be confirmed', // Reason clause of `commandFailure.failed`.
    delete: 'Delete', // The menu item and the button of its question (File Explorer, VS Code — from knowledge); as `agent.rowCancelReserved`.
    // Why the menu item is dimmed, after `renameInTree` and `renameBuiltin`.
    deleteInTree: 'Remove this folder in the folder tree',
    deleteBuiltin: 'The built-in folder cannot be deleted',
    // While it is read what the delete would do. GNOME Files: "Preparing to delete %'d file" (`nautilus-file-operations.c`, read 2026-12-29).
    deletePreparing: 'Preparing to delete…',
    // The question before a delete: `agent.deleteTitle`, PRD R18 and the S90 TRD (decision 11).
    deleteTitle: 'Delete “{name}”?',
    deleteTitleMany: 'Delete {n} items?',
    deleteAnyway: 'Delete anyway',
    deleteDetach: 'Move and remove references too',
    withContents: '{name} and everything in it',
    movedToTrash: 'It is moved to the .trash folder of its library folder.',
    movedToTrashMany: 'They are moved to the .trash folder of their library folder.',
    referenceThem: '{n} items reference them.', // `referencedBy` for several deleted at once.
    referenceThemOne: '1 item references them.',
    newAgentPresetResets: 'Removing the references resets “{setting}” to {preset}.', // PRD R44.
    unsavedLost: 'Unsaved changes to {names} will be lost.',
    unsavedUnknown: 'Unsaved changes could not be checked.',
    shippedBack: '“{command}” brings the shipped version back, not edits.',
    deleteFailed: 'Could not delete {name}: {err}',
    deleteFailedMany: 'Could not delete {n} items: {err}',
    deleteMayFinish: 'Delete may still finish — check the list.', // As `agent.cancelReservedMayFinish`.
    // Reason clauses of a delete; no product's wording was found, so they follow the other reasons here.
    whyNoAnswer: 'Engram did not answer in time',
    whyTrashUnusable: 'its .trash folder cannot be used',
    whyAgentsNotChanged: 'the references of the agents could not be removed, so nothing was deleted',
    // ADR-0515 decision 4: a built-in file that differs from the one Engram ships, and the two ways back.
    editedDefault: 'Edited — differs from the file Engram ships',
    restoreDefault: 'Restore default',
    restoreDefaultFailed: 'Could not restore {name}: {err}',
    restoreDeletedDefaults: 'Restore deleted defaults',
    restoreDeletedFailed: 'Could not restore the deleted defaults: {err}',
  },
  libraryDetail: {
    presets: 'Presets {n}',
    agents: 'Agents {n}',
    files: 'Files {n}',
    filesPending: 'Files',
    indirect: '{name} (indirect)',
    filesPartial: 'Some folders of this skill could not be listed.',
    noDescription: 'No description',
    backendFields: 'Backend fields: {names}',
    noBackendFields: 'No backend fields',
    frontMatter: 'Front matter',
    problemLine: 'This line does not read.',
    notText: 'Not a text file — {size}.',
    truncated: 'Showing the first 64 KB.',
    openInEditor: 'Open in editor',
    revealed: 'This file type is not opened here, so its folder was shown instead.',
    sizeBytes: '{n} bytes',
    sizeKb: '{n} KB',
    sizeMb: '{n} MB',
    selectedCount: '{n} items selected',
    countFolder: 'Folders {n}',
    countInstruction: 'Instructions {n}',
    countSkill: 'Skills {n}',
    countHook: 'Hooks {n}',
    countSettings: 'Settings {n}',
    countPreset: 'Presets {n}',
    countFile: 'Files {n}',
    readFailed: 'This item could not be read: {why}',
    filesFailed: 'The files of this skill could not be listed: {why}',
    fileFailed: 'This file could not be read: {why}',
    openFailed: 'This file could not be opened: {why}',
    revealFailed: 'This preset could not be shown: {why}',
    focusFailed: 'This agent’s preset slot could not be shown: {why}',
    toggleFailed: 'This list could not be opened or closed: {why}',
    noPresetSlot: 'No preset slot is open for this agent.',
    whyNotFound: 'it is no longer there',
    whyOutsideSkillFolder: 'the file is not inside its skill folder',
    whyOutsideMount: 'the file lies outside its library folder',
    whyPathAlias: 'its name on disk differs from the one asked for (a short name)',
    whyCursorInvalid: 'the file list changed while it was read — select the skill again',
    whyPathThroughLink: 'its path goes through a link',
    whyLibraryUnavailable: 'its library folder cannot be read',
    whyOther: 'refused ({code})',
  },
  presetEditor: {
    editorLabel: 'Preset {name}',
    sectionPresets: 'Presets',
    sectionInstructions: 'Instructions',
    sectionSkills: 'Skills',
    sectionHooks: 'Hooks',
    sectionSettings: 'Settings',
    sectionFolders: 'Folders',
    usedBy: 'Used by {n} agents',
    usedByOne: 'Used by 1 agent',
    unsaved: 'Unsaved changes',
    undo: 'Undo', // The tooltips add the key that runs it (`withKey`, ADR-0535).
    redo: 'Redo',
    save: 'Save',
    lock: 'Keep this preset in the editor', // ADR-0524: the padlock before the name — its icon (open / closed) is the only cue.
    lockFailed: 'The lock did not change: {why}',
    unlockFailed: 'This preset is gone, but its lock could not be released: {why}', // ADR-0524 d3: sent again on the next read.
    saving: 'Saving…',
    saveFailed: 'Last save failed: {why}',
    dismissFailure: 'Dismiss',
    readFailed: 'This preset could not be read: {why}',
    checkFailed: 'The edits could not be checked: {why}',
    whyRefusedItems: 'the edits do not fit — {items}',
    refusedItem: '{path} in {list} ({code})',
    whyNotFound: 'the preset is no longer there (moved, renamed or deleted)',
    whyLibraryUnavailable: 'its library folder cannot be read',
    whyGenerationStale: 'the library folders changed since this preset was read',
    whyRevMismatch: 'the file changed during the save — save again',
    whyOther: 'refused ({code})',
    loading: 'Loading…',
    add: 'Add to {section}',
    remove: 'Remove {name}',
    notFound: 'Not found',
    folderNotFound: 'Folder not found — {path}',
    cannotBeRead: 'Cannot be read',
    problems: 'Problems',
    skippedLine: '{reason} · will be skipped',
    more: '+{n} more',
    containsBlocking: 'Contains blocking problems',
    containsSkipped: 'Contains items that will be skipped',
    closeCardCmd: 'Close the detail card',
    undoCmd: 'Undo',
    redoCmd: 'Redo',
    saveCmd: 'Save preset',
  },
  presetDrafts: {
    revert: 'Revert',
    revertTooltip: 'Discard the unsaved changes of this preset',
    changedMeanwhile: 'Original changed meanwhile — saving writes these lists over it',
    draftFailed: 'This change could not be kept: {why}',
    whyBusy: 'a save of this preset is under way',
    whyNoAnswer: 'the save may not have completed — save again to be sure',
    whyDaemonChanged: 'another daemon is connected now ({connected})',
    whyDaemonUnknown: 'the connected daemon could not be identified ({why})',
    whyLinkChanged: 'the daemon connection changed during the save — save again',
    whyChangedMeanwhile: 'original changed meanwhile — open it to save',
    whyReadFailed: 'the original could not be read ({why})',
    whyGone: 'the draft was discarded meanwhile',
    whyQuitting: 'the app is quitting',
    closeTitle: 'Save changes to {name}?',
    closeSave: 'Save',
    closeDontSave: "Don't save",
    stillSavingTitle: '{name} is still saving…',
    stillSavingBody: 'The app quits once the save is through, or asks again if it does not go through.',
    unsavedCount: '{n} unsaved',
    unsavedList: 'Unsaved presets',
    rowSaving: 'Saving…',
    saveAll: 'Save All',
    discardAll: 'Discard All',
    discardAllTitle: 'Discard the unsaved changes of {n} presets?',
    discardAllOne: 'Discard the unsaved changes of 1 preset?',
    discardAllBody: 'Each preset goes back to what its file holds.',
    unwritten: 'Drafts could not be written to disk',
    openFailed: 'Could not show {path}: {why}',
    saveAllFailed: 'Save All failed: {why}',
    discardAllFailed: 'Discard All failed: {why}',
    whyNotRead: 'the preset could not be read ({why})',
    savedOlder: 'Saved, but the changes made during the save are not saved yet',
    revertFailed: 'The changes could not be discarded: {why}',
    cancelFailed: 'The quit could not be cancelled: {why}',
    notFollowed: 'Unsaved drafts still name the old paths: {why}',
    notFollowedDelete: 'Unsaved drafts may still name the deleted items: {why}', // Nothing says whether a draft names one.
  },
  presetEditorB: {
    cardLabel: 'Details of {name}',
    closeCard: 'Close',
    showInGraph: 'Show in reference graph',
    revealFailed: '{name} could not be shown in the library: {why}',
    noLibrarySlot: 'this editor is not in a library slot',
    folderFailed: 'The folder preview could not be read: {why}',
    folderUnlisted: 'The folder could not be listed: {why}',
    folderTruncated: 'The listing stopped at its limit — not every file is shown.',
    folderSkipped: 'Could not be read: {paths}',
    folderPredicted: 'predicted',
    folderUnread: 'Some files got no answer ({why}) — the list may lack what they decide.',
    folderLoadsNothing: 'Loads nothing',
    folderUnsure: '{path} — not sure ({why})',
    folderMalformed: '{path} — skipped ({code})',
    modeTerminal: 'Terminal',
    modeStreamJson: 'JSON',
    kindInstructions: 'Instructions',
    kindRule: 'Rule',
    kindSkill: 'Skill',
    kindAgent: 'Agent',
    kindCommand: 'Command',
    kindSkillRoot: 'Skill folder',
  },
  presetEditorC: {
    searchInstructions: 'Search instructions',
    searchSkills: 'Search skills',
    searchHooks: 'Search hooks',
    searchSettings: 'Search settings',
    searchPresets: 'Search presets',
    typeToSearch: 'Type to search',
    searching: 'Searching…',
    noResults: 'No results for "{query}"',
    searchFailed: 'The search did not go through: {why}',
    noDescription: 'No description',
    alreadyAdded: 'Already added',
    cycle: 'A preset cannot include itself',
    wouldCycle: 'Would create a cycle', // ADR-0524 d5: a dimmed "+" row or ⇐ — the preset reaches the edited one.
    conflictsWith: 'Conflicts with {name}', // ADR-0524 d5: {name} = the skill name two loaded skills share.
    otherKind: 'Another kind of item',
    notInLibrary: 'Not in the library',
    replaceWith: 'Replace {name} with…',
    relink: 'Relink',
    relinkLabel: 'Relink {name}',
    relinked: 'Relinked',
    relinkedMore: 'Relinked · found and relinked {n} more',
    relinkSkippedOne: '1 file could not be rewritten',
    relinkSkipped: '{n} files could not be rewritten',
    relinkStopped: 'Stopped before the end ({code}) — relink again once that is cleared',
    relinkFailed: 'Not relinked: {why}',
    rereadFailed: 'The old folder could not be re-read: {why}',
    rereadPartial: 'The old folder was not fully re-read — {why}',
    whyItemGone: 'the chosen item is no longer there',
    whyKindMismatch: 'it is of another kind',
    whyLibraryUnavailable: 'its library folder cannot be read',
    whyStale: 'the library folders changed since the search opened — open it again',
    whyOther: 'refused ({code})',
    addSelectedInstruction: 'Add selected instruction',
    addSelectedSkill: 'Add selected skill',
    addSelectedHook: 'Add selected hook',
    addSelectedSettings: 'Add selected settings',
    addSelectedPreset: 'Add selected preset',
    selectFirstInstruction: 'Select an instruction in a library slot first',
    selectFirstSkill: 'Select a skill in a library slot first',
    selectFirstHook: 'Select a hook in a library slot first',
    selectFirstSettings: 'Select a settings file in a library slot first',
    selectFirstPreset: 'Select a preset in a library slot first',
    added: '{n} added',
    skippedCycle: '{n} could not be added (cycle)',
    skippedKind: '{n} could not be added (another kind)',
    skippedPresent: '{n} already added',
    skippedConflict: '{n} could not be added (name conflict)',
    skippedMissing: '{n} not in the library',
    selectionCheckFailed: 'The selection could not be checked: {why}',
    pickerHint: 'Attached automatically to every new agent. Existing agents keep their presets.',
    pickerNone: 'None',
    pickerDefault: 'Default (built-in)',
    pickerLoading: 'Loading…',
    pickerReadFailed: 'The setting could not be read: {why}',
    pickerSetFailed: 'Not changed: {why}',
    builtInGroup: 'Built in',
  },
  presetEditorE: {
    formLabel: 'Add a folder',
    pathLabel: 'Folder path',
    pathPlaceholder: 'Absolute folder path',
    browse: 'Browse…',
    pickTitle: 'Select a folder for this preset',
    add: 'Add',
    checking: 'Checking the folder…',
    refused: 'Not added — {reason}',
    duplicate: 'Already in this preset: {path}',
    checkFailed: 'The folder could not be checked: {why}',
    whyNoPath: 'the answer named no folder',
    pickFailed: 'The folder picker did not open: {why}',
  },
  presetEditorD: {
    reorderHandle: 'Drag to reorder (Alt+↑ / Alt+↓)',
    tagCommon: 'Common',
    tagLabel: 'Harness tag of {name}: {tag}',
    tagsFailed: 'The harness tags could not be read: {why}',
  },
  graphLinks: {
    graph: 'Graph', // The Graph button's label at the right end of the library detail pane header (icon + label).
    showInGraph: 'Show in reference graph', // The Graph button's tooltip and the library list / tree menu entry.
    graphFailed: '{name} could not be shown in the reference graph: {why}',
    notInGraph: 'Not in the reference graph',
    noEmptySlot: 'No empty area for the reference graph — clear or split an area first.',
    viewerClosed: 'The reference graph viewer closed before it could be shown — press again.',
    goToLocation: 'Go to location', // A reference graph node's right-click entry.
    revealFailed: '{name} could not be shown in the library: {why}',
    agentFailed: 'The agent {name} could not be shown: {why}',
    dismiss: 'Dismiss',
  },
  agentPresets: {
    editorLabel: 'Presets of {name}',
    areaWorkingFolder: 'Working folder',
    areaPresets: 'Presets',
    noPresets: 'No presets attached.',
    takesNoPresets: 'This backend takes no presets.', // An agent whose backend has no settings check (agent.presets takes_presets: false).
    readFailed: "The agent's presets could not be read: {why}",
    blocksFailed: 'The launch check could not be read: {why}',
    collapseFailed: 'The area could not be folded: {why}',
    openFailed: 'The area could not be opened: {why}',
    collapsedNotRedrawn: 'Folded, but this window could not redraw it: {why}',
    openedNotRedrawn: 'Opened, but this window could not redraw it: {why}',
    dimOtherBackend: '{backend} only — not loaded for this agent ({agent})', // Tooltip of a dimmed row tagged for another backend (SD24).
    dimSettingsOtherBackend: '{backends} settings only — not loaded for this agent ({agent})', // Tooltip of a dimmed settings row whose file has fields only for other backends (SD24, ADR-0503 d5).
    folderPath: 'Working folder path',
    apply: 'Apply',
    browse: 'Browse…',
    pickTitle: 'Select the working folder',
    pickFailed: 'The folder picker did not open: {why}',
    lockRunning: 'Running — stop it to change',
    lockConversed: 'Agent has a conversation — create a new agent',
    lockPreparing: 'Starting — wait for it to finish',
    lockChanging: 'Changing the folder…',
    lockOther: 'Cannot be changed now ({reason})',
    folderTimedOut: 'Folder did not answer in time — {path}',
    folderNotFound: 'Folder not found — {path} ({why})',
    setFailed: 'Not changed: {why}',
    defaultDescription: 'Engram guide, Engram messages · control channel, claude auto-update off', // The default preset's line in an agent slot (PRD R32).
    whyNotAbsolute: 'not an absolute path',
    whyMissing: 'missing',
    whyNotAFolder: 'not a folder',
    whyShareNotReachable: 'its network share is not reachable',
  },
  agentPresetsEdit: {
    detachDefaultTitle: 'Detach Default (built-in)?', // ADR-0498 d2: × on the default preset asks first (PRD R32).
    detachDefaultBody: 'The agent loses the Engram guide, Engram messages and the control channel.',
    detach: 'Detach',
    attachFailed: 'Not attached: {why}',
    detachFailed: 'Not detached: {why}',
    reorderFailed: 'Not moved: {why}',
    reorderStale: 'Not moved — the presets changed since they were read; they are shown as they are now.',
    detachStale: 'Not detached — the presets changed since they were read; they are shown as they are now.',
    skipped: '{n} not attached — {items}', // agent.attachPreset applied the rest; {items} = skippedItem lines joined by '; '.
    skippedItem: '{item} ({why})',
    whyNotFound: 'not found in the library',
    whyAgentGone: 'the agent no longer exists',
    whyWrongKind: 'not a preset',
    whyAlreadyPresent: 'already attached',
    whyItemPathInvalid: 'not a library path',
    whyLibraryUnavailable: 'the library cannot be read',
    whyMountUnavailable: 'the library folder {mount} cannot be read',
    whyStale: 'the library folders changed since they were read — they are read again, try again',
    whyRevMismatch: 'the presets changed since they were read',
    whyOrderMismatch: 'the order does not match the attached presets',
    whyDefaultDetach: 'Default (built-in) is detached only after a confirmation',
    whyOther: 'refused ({code})',
  },
  agentTree: {
    presets: 'Presets…', // Agent tree row menu — opens the agent's preset slot (agentPresets.open).
    showInGraph: 'Show in reference graph', // Agent tree row menu (PRD OD6).
    duplicate: 'Duplicate', // Agent tree row menu — the copy is named by the daemon '<name>(1)' (ADR-0386 d8).
    // The launch cue after about 0.3 s (PRD OD8) — the words on the row beside ⟳, its hover text and accessible name.
    starting: 'Starting…',
    presetsFailed: 'Opening presets failed: {err}',
    duplicateFailed: 'Duplicate failed: {err}',
    // Duplicate answered TIMEOUT — the copy may still be made; the profile list is re-read.
    duplicateMayFinish: 'Duplicate may still finish — check the tree.',
    selectCommand: 'Select an agent tree row', // The agentTree.select command's title.
    // A launch-block reason as the row writes it for a finger: why first, so a narrow tree cuts what it is about, not the reason.
    blockReasonCauseFirst: '{reason} — {subject}',
    blockReasonSeparator: '; ', // Between launch-block reasons written on one line (a finger's row and the row's accessible description), and between two failures in that description.
    // Rows of the other PCs' agents (ADR-0550): the agents past the shown ones, and the one item of such a row's menu.
    moreAgents: '{count} more',
    copyMailAddress: 'Copy mail address',
    copyMailAddressFailed: 'Could not copy the mail address.',
    // "Create agent" with no row to say it at — a band (`createFailures.ts`).
    createFailed: 'Could not create the agent: {err}',
    createdNotStarted: 'The agent was created but not started: {err}',
    createMayFinish: 'The agent may still be created — check the agent tree.',
    dismissCreateFailed: 'Dismiss agent notice',
  },
  launchNotice: {
    title: 'Launch notice - {agent}', // The launch-notice popup's title (PRD SD46 · ADR-0491 d7); {agent} = the tree's name.
    close: 'Close',
  },
  // The shared UI parts' own words (`components/ui/`).
  ui: {
    moreActions: 'More actions', // The ⋮ button at the end of a list row.
    moreActionsFor: 'More actions for “{name}”', // The same button, naming its row.
    clearSearch: 'Clear search',
  },
  // The bands only a phone shows.
  phone: {
    noPcAdded: 'No PC added yet.',
    cannotSave: 'Engram cannot save on this phone. Tabs are lost when the app closes, and settings cannot be changed.',
    // The connection band of a phone (`api/connectionBand.ts`) — also the state in the PC's row.
    connecting: 'Connecting to {pc}…',
    reconnecting: 'Reconnecting…',
    unreachable: 'Could not connect to {pc}. Check that the PC is on and Engram is running.',
    offline: 'No internet connection.',
    linkFailed: 'The connection could not be started on this phone.',
    waiting: 'Waiting for the PC to add this phone.',
    waitingHow: 'On the PC, open Settings › PC connection, turn on “Allow phones to connect”, then press Add next to this ID.',
    removed: 'This phone was removed on the PC.',
    askAgain: 'Ask again',
    accessOff: 'Phone access is turned off on the PC.',
    updateApp: 'Update Engram on this phone to connect.',
    updatePc: 'Update Engram on the PC to connect.',
    updateEither: 'Engram on this phone and on the PC are different versions. Update the older one to connect.',
    // Settings › PC connection on a phone.
    pc: 'PC',
    thisPhone: 'This phone',
    noId: 'This phone has no ID.',
    idChanged: 'This phone has a new ID. It has to be added again on {pc}.',
    problem: 'A problem on this phone: {error}',
    newIdLine: 'The PC must add this phone again',
    newIdBody: 'This phone’s ID changes. Remove the old ID on the PC and add this phone again.',
    descLan: 'Finds the PC on the same Wi-Fi or wired network.',
    descRelay: 'Connects to a PC on another network too. The server’s operator can see the ID and IP.',
    methodsNote: 'On another network, the phone and the PC must both use the same relay server.',
    idHint: 'On the PC, copy the ID from Settings › PC connection › This PC.',
    addressHelp: 'Leave it empty to find it automatically.',
    nameTooLong: 'A name has up to {max} characters.',
    removePcBody: 'This phone disconnects from it. Your tabs stay.',
    otherPcs: 'Other PCs of {pc}',
    otherPcsLater: 'Shown once this phone is connected.',
    ownId: 'That ID belongs to this phone.',
    refusedEdit: 'Couldn’t change the PC.',
    onlyOnPc: 'This can only be done on the PC.',
    // The page's own commands on a phone (`commands/phoneLinkCommands.ts`).
    statusCmd: 'Phone connection status',
    setPcCmd: 'Set the PC this phone uses',
    removePcCmd: 'Remove the PC this phone uses',
    askAgainCmd: 'Ask the PC again',
    newIdCmd: 'Make a new ID for this phone',
    setMethodsCmd: 'Set this phone’s connection methods',
  },
  // The phones on the PC's page (`slots/settings/pcLink/phones.tsx`).
  phones: {
    title: 'Phones',
    access: 'Allow phones to connect',
    accessLine: 'Phones you add can use everything in this app',
    // ADR-0573: what leaves this PC — the second line a description may have (ui-rules R32); the PCs' switch leaves it to the method's row.
    accessExposes: 'Turning this on makes this PC’s name and ID visible on the local network',
    accessNotSaved: 'Could not save the setting. Phones may be able to connect again after the daemon restarts.',
    none: 'No phones added yet.',
    asking: 'Phones asking to connect',
    phone: 'Phone',
    rename: 'Rename…',
    renameTitle: 'Rename “{name}”',
    addTitle: 'Add phone',
    addHint: 'Check that the phone shows the same ID.',
    nameHelp: 'Shown in the list of phones.',
    nameCharacters: 'A phone name cannot contain @ or invisible characters.',
    nameTaken: 'A phone in the list has this name.',
    alreadyAdded: 'That phone is already added.',
    removeTitle: 'Remove the phone “{name}”?',
    removeBody: 'It is disconnected and can no longer use this PC.',
    removeNotSaved: 'Could not save the removal. The phone may be listed again after the daemon restarts.',
    gone: 'That phone is no longer in the list.',
    noAnswerIgnore: 'Engram did not answer in time. The phone may have been ignored.',
    refusedAdd: 'Couldn’t add the phone.',
    refusedRename: 'Couldn’t rename the phone.',
    refusedRemove: 'Couldn’t remove the phone.',
    refusedIgnore: 'Couldn’t ignore the phone.',
    // Under the ID field of [Add PC].
    notPc: 'That ID belongs to a phone. Phones have their own section on this page.',
  },
  // Menus a finger opens where the PC drags, right-clicks or double-clicks (`src/device/`).
  touch: {
    // A tab's menu. "Move left" / "Move right" = Windows Terminal's tab menu.
    tabRename: 'Rename',
    tabMoveLeft: 'Move left',
    tabMoveRight: 'Move right',
    tabIntoSplit: 'Move into split…', // Goes on to the four sides.
    splitHeading: 'Which side of “{name}”?', // Above the four sides; {name} = the tab it goes into.
    // The words of VS Code's "Panel Position".
    sideLeft: 'Left',
    sideRight: 'Right',
    sideTop: 'Top',
    sideBottom: 'Bottom',
    tabClose: 'Close',
    // An agent row's way under another agent, and the list it opens.
    moveUnder: 'Move under…',
    moveUnderTitle: 'Where should “{name}” go?',
    topLevel: 'Top level',
    topLevelHint: 'Not under any agent',
    // A preset editor row's (Chrome's language list).
    rowUp: 'Move up',
    rowDown: 'Move down',
    // The band of a refused move of a tab's menu.
    tabMoveFailed: 'Could not move the tab: {err}',
    dismissTabMoveFailed: 'Dismiss tab notice',
  },
  // The folder picker of a phone (`device/FolderPickerDialog.tsx`).
  folders: {
    path: 'Folder on the PC',
    open: 'Open',
    up: 'Up one level',
    select: 'Select',
    none: 'No folders here.',
    showHidden: 'Show hidden folders',
    waiting: 'Waiting for the PC…',
    tryAgain: 'Try again',
    truncated: 'Only the first {count} folders are listed. Type the path of any other.',
    unspellable: 'Folders left out because their names cannot be shown: {count}',
    notFound: 'There is no such folder on the PC.',
    timedOut: 'The folder did not answer. It may be on a network drive that is not connected.',
    stillWaiting: 'The PC is still waiting for this drive to answer. Try again in a moment.',
    unreadable: 'The PC could not open this folder.',
    badPath: 'Type the full path of a folder, such as C:\\work.',
    failed: 'Could not read the folders: {why}',
  },
  // The band of a click whose command failed or whose answer was lost (`KeybindingNotices.tsx`); a key's are `keybindings.keyRunFailed` · `keyRunMayFinish`.
  commandFailure: {
    failed: '{command} failed: {error}',
    mayFinish: '{command} may still finish — check before trying again.',
    left: '{command} {item}: {left}', // It went through; {left} = `leftBehind` (`newItem.ts`).
    dismiss: 'Dismiss notice',
  },
} as const

export type EnTable = typeof en

deepFreeze(en)
