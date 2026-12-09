# Library right pane and attached-item card: content preview vs metadata/info

Status: research complete (light), not reviewed. Date: 2026-12-09.
Method: official docs fetched with WebFetch/curl (Microsoft, Apple, JetBrains, KDE userbase, Claude Code docs, Ghisler wiki) and source read from raw.githubusercontent.com / gh API tree listings (microsoft/vscode, microsoft/vscode-docs, KDE/dolphin, KDE/kio, open-webui/open-webui, MicrosoftDocs/win32). Memory not used as evidence. Tags: certain = quoted from a fetched source; likely = inferred from a quoted source; unverified = not fetched or source blocked.
Companion: docs/research/inspect-attached-item-content-2026-12-09.md (how to inspect attached items; not redone here).

## Conclusions (first)

1. Peers split into two families. Pure content previewers: Windows Explorer preview pane, Total Commander Quick View, macOS Quick Look, GNOME Sushi, VS Code single-click preview tab. Content-plus-metadata panes: Finder Preview pane and Dolphin Information panel show a thumbnail-style preview on top and the metadata list under it. No peer found whose default right pane is metadata only; metadata-only exists only as a separate, explicitly toggled pane (Explorer "details pane", Alt+Shift+P).
2. For text, the dominant default is "show the content". Metadata is secondary: either below the content (Finder, Dolphin) or in a separate pane (Explorer).
3. Preview is read-only and does not launch the app: Explorer preview handlers are "lightweight, rich, read-only" and "called when an item is selected" (certain).
4. Where the preview is a side pane, it is toggleable and in most cases off or on by explicit user choice (Explorer Alt+P, Finder View > Show Preview, Dolphin previewsShown default true). Content is read lazily on selection.
5. Cost is bounded by laziness plus short debounce plus size/line caps, not by avoiding content: Dolphin Information panel waits 200 ms after a selection change before loading (source), keeps the old preview 100 ms to avoid flicker; Lister/Quick View keeps about 64 KB in memory; VS Code switches off tokenization above 20 MB or 300,000 lines.
6. Prompt-asset UIs are mixed: Open WebUI lists prompts with a one-line truncated content snippet plus a full-text hover tooltip, and a click navigates to an editor page; Claude Code's skill listing holds only the description (context mechanism, not a UI pane). I found no prompt-library UI documenting a right pane that renders the full body on selection.
7. Our prompt assets are small text files, so the peers' cost concerns (huge files, remote filesystems) apply only as guards, not as a reason to withhold content.

## Recommendation (summary; details in the return message)

- Right pane for a non-preset item: header (title, location) then the body content (scrollable, read-only, capped) then references and Graph. Content first because that is what every content-family peer leads with; metadata under it matches Finder/Dolphin.
- Card: same component, same order, smaller height. Pane/card content on by default; offer one "Show preview" toggle in the pane (precedent: Dolphin previewsShown, Explorer Alt+P, Finder Show Preview).
- Guards: load on selection only, ~200 ms debounce while arrowing, discard stale results, byte cap with "Open in editor" fallback, skill = SKILL.md only.

## Per-peer findings

### Windows File Explorer (certain for keys and handler contract)
- Keys: Windows 11 table: Alt+P "Show or hide the preview pane."; Alt+Shift+P "Show or hide the details pane." (https://support.microsoft.com/en-us/windows/keyboard-shortcuts-in-windows-dcc61a57-8ff0-cffe-9796-cb9706c75eec). Windows 10: Alt+P "Display the preview panel."
- Two panes: preview pane = content, details pane = metadata. They are separate toggles, so metadata and content are not shown together unless both are on.
- Handler contract: "Preview handlers are called when an item is selected to show a lightweight, rich, read-only preview of the file's contents in the view's reading pane. This is done without launching the file's associated application." (MicrosoftDocs/win32 docs/desktop-src/shell/preview-handlers.md lines 2, 11). "Preview handlers always run out of process" (Server Model Options). "Do not read data from these sources until IPreviewHandler::DoPreview is called." (line 59) = lazy read.
- Default on/off for a fresh install: unverified (not in fetched docs).
- Numeric size cap: not documented in the fetched page (unverified).

### macOS Finder and Quick Look (certain for quotes; default state unverified)
- Preview pane: "If you don't see the Preview pane, choose View > Show Preview." The pane shows a thumbnail-style preview and "a comprehensive list of all the metadata for the file." "Choose View > Show Preview Options" to choose which details appear (https://support.apple.com/guide/mac-help/use-the-preview-pane-in-the-finder-on-mac-mchl1e4644c2/mac). So content and metadata are together; preview above, metadata list below (order: likely, from "thumbnail-style preview ... and ... metadata").
- Quick Look: "On your Mac, select one or more items, then press the Space bar." Arrow keys: "Click the arrows near the top-left of the window or press the Left Arrow or Right Arrow key." (https://support.apple.com/guide/mac-help/use-quick-look-to-preview-files-mh14119/mac). Transient, key-triggered.
- Apple's pages did not state which Finder views support the pane (unverified). Gallery view: "Gallery view lets you flip through your files and folders visually." (mchlp2605).
- Size limits for Quick Look: not documented in fetched pages (unverified).

### KDE Dolphin Information panel (certain from source)
- Doc: "This panel displays a preview or an icon of the currently selected file/folder." plus change date, size, rating/comment/tags (https://userbase.kde.org/Dolphin/File_Management).
- Setting previewsShown default true: KDE/dolphin src/panels/information/dolphin_informationpanelsettings.kcfg lines 9-11 (`previewsShown`, `<default>true</default>`). previewsAutoPlay default false (lines 13-15).
- Layout: preview widget, name label, then a scrollable metadata area (Baloo FileMetaDataWidget) in informationpanelcontent.cpp (lines 62-132; order likely).
- Debounce: informationpanel.cpp lines 398-410: m_infoTimer 300 ms (hover), m_urlChangedTimer 200 ms single shot, m_resetUrlTimer 1000 ms. informationpanelcontent.cpp lines 52-58: "Initialize timer for disabling an outdated preview with a small delay. This prevents flickering if the new preview can be generated..." interval 100 ms.
- Size cap: KIO PreviewJob reads "MaximumSize" (kio src/gui/previewjob.cpp line 401, default numeric_limits max = unlimited for local) and skips items larger (line 424). Dolphin settings page: DefaultMaxLocalPreviewSize = 0 shown as "files of any size", remote default 0 = "no file" (dolphin src/settings/interface/previewssettingspage.cpp lines 31-32, 71-84). Preview is a generated thumbnail, not a scrollable body.

### GNOME Files / Sushi (certain for existence; keys unverified)
- "Sushi, a quick previewer for Files (nautilus)"; apps call ShowFile on org.gnome.NautilusPreviewer2 (https://raw.githubusercontent.com/GNOME/sushi/master/README.md). Transient overlay like Quick Look. Space key and size caps: unverified (GNOME help URL 404).

### Total Commander Quick View (certain via Ghisler wiki)
- "This command opens a separate Lister window inside Total Commander file panel", default Ctrl+Q; closed by Ctrl+Q again or choosing another drive (https://www.ghisler.ch/wiki/index.php/Lister). Content only, no metadata.
- Size: "Lister allows to view files of any size" in text/binary/hex modes; keeps about 64 KB in memory and loads the rest as you scroll (wiki summary; exact wording per fetch). Other modes load the whole file. No separate Quick View limit stated.

### VS Code (certain)
- Single click in Explorer = preview editor: "When you single-click or select a file in the Explorer view, it is shown in a preview mode and reuses an existing tab (preview tab)... When you start editing the file or use double-click to open the file from the Explorer, a new tab is dedicated to that file." Italic tab title. Settings workbench.editor.enablePreview, enablePreviewFromQuickOpen (microsoft/vscode-docs docs/editing/getting-started/userinterface.md around lines 444-455). Default on (implied by "If you prefer not to use preview mode...").
- For markdown, the single-click content shown is the SOURCE text; rendered preview is a separate command (docs/languages/markdown.md lines 240-248, markdown.togglePreview).
- No metadata alongside; file location lives in tab/breadcrumbs.
- Large-file guards (source): microsoft/vscode src/vs/editor/common/model/textModel.ts lines 189-191: LARGE_FILE_SIZE_THRESHOLD = 20 * 1024 * 1024 (20 MB), LARGE_FILE_LINE_COUNT_THRESHOLD = 300 * 1000, LARGE_FILE_HEAP_OPERATION_THRESHOLD = 256 * 1024 * 1024 characters. Lines 332-346: "If a model is too large at construction time, it will never get tokenized, under no circumstances." (feature degradation, not refusal).
- Open confirmation limit: src/vs/platform/files/common/files.ts getLargeFileConfirmationLimit: local 1024 MB ("Local almost has no limit in file size"), remote 10 MB ("pick a low limit to avoid potentially costly file transfers"), web 50 MB. Throws FILE_TOO_LARGE above a limit (line 362 comment).
- Debounce while arrowing in Explorer: unverified.

### JetBrains Project view (certain)
- "Enable the preview tab that allows you to view files in a single tab one by one without opening each file in a new tab." Option: Project tool window Options > Behavior > Enable Preview Tab. "Open an item in the editor by clicking it in the Project tool window once" (Open Files with Single Click); that option cannot be disabled while preview tab is on (https://www.jetbrains.com/help/idea/project-tool-window.html). Content-first, same pattern as VS Code.

### Obsidian file explorer (likely)
- The File explorer core-plugin page describes create/delete/rename/sort/auto-reveal and a context menu with "open in new tab/window"; it describes no preview or details pane (obsidian-help en/Plugins/File explorer.md, via WebFetch summary). Clicking opens the note itself in the editor (likely; not quoted). Page preview exists as hover only (en/Plugins/Page preview.md exists in tree; text not fetched, unverified).

### Unreal Content Browser (unverified)
- The fetched Content Browser page does not cover thumbnails, tooltips or a details panel (only "Adjust thumbnail display, Asset filtering..." in the settings summary). Not found.

### Unity Project window / TextAsset inspector (unverified)
- Docs URLs 302/404; UnityCsReference has no TextAssetInspector source (tree listing shows only Runtime/Export/Scripting/TextAsset*.cs). A web search found no source documenting an inspector character cap. Not found.

### Notion / Confluence page trees
- Not researched (not relevant enough for light depth).

### Prompt-asset tools (Q3)
- Open WebUI Workspace > Prompts (certain, source): src/lib/components/workspace/Prompts.svelte lines 608-623: a row link to `/workspace/prompts/${prompt.id}` and `<Tooltip content={prompt.content}...><div class="truncate text-xs ...">{prompt.content}</div></Tooltip>`: one truncated line in the row, full text as hover tooltip; click navigates to the edit page (line 177 goto). No right pane.
- Claude Code skills (certain, context mechanism): "In a regular session, skill descriptions are loaded into context so Claude knows what's available, but full skill content only loads when invoked." Listing text capped: "the combined description and when_to_use text is truncated at 1,536 characters in the skill listing" (https://code.claude.com/docs/en/skills). Precedent for description-only as the summary tier and for a hard char cap on a list-level summary, not for a UI pane.
- Continue: rules are viewed via "the pen icon above the main toolbar", listed in toolbar order, shown as one joined text (https://docs.continue.dev/customize/deep-dives/rules). Per-rule selection behavior not documented there (unverified).
- LM Studio presets doc page has no UI text (unverified). Cursor rules docs URL redirected to an unrelated domain; not fetched (unverified).

## Read-cost guards with precedent

| Guard | Precedent | Tag |
|---|---|---|
| Read only when an item is selected, never prefetch the whole tree | Explorer: "called when an item is selected"; "Do not read data ... until DoPreview is called" | certain |
| ~200 ms debounce while arrowing; keep the old content for ~100 ms to avoid flicker | Dolphin m_urlChangedTimer 200 ms, outdated-preview timer 100 ms | certain |
| Drop stale results when selection changed | Dolphin outdated-preview mechanism; generic otherwise | likely |
| Out-of-process / non-blocking load, read-only | Explorer preview handlers run out of process, read-only | certain |
| Byte cap with a fallback action | Lister keeps ~64 KB in memory, streams the rest; Dolphin MaximumSize skip; VS Code 20 MB / 300k-line degradation | certain |
| Per-source limits (remote smaller) | VS Code 1024 MB local / 10 MB remote / 50 MB web | certain |
| Preview toggle | Dolphin previewsShown; Explorer Alt+P; Finder Show Preview | certain |
| Cache of the last previews | no peer documentation found | unverified |

## Not found / blocked
- Explorer default pane state and any size cap; Finder/Quick Look size limits and default pane state; Quick Look debouncing.
- Dolphin docs on docs.kde.org (404); GNOME help (404); Total Commander official webhelp (404, wiki used).
- Unity TextAsset inspector behavior; Unreal Content Browser preview/tooltips; Notion/Confluence.
- Cursor and LM Studio UI behavior; Continue per-rule view.
- VS Code Explorer arrow-key debounce; the exact docs text for editor.largeFileOptimizations (settings page did not contain it; source constants used instead).
