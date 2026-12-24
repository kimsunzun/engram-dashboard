# S25 re-audit branch B — pickers and search popovers (W21, W33, W34)

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-09 |
| Feeds | S25 spec-brief re-audit, branch B (figure 4 settings picker and row, figure 5 Relink) |
| Input | scratchpad reaudit-weak.md rows W21, W33, W34 |

All quotes below were read from the source file at the URL given (fetched 2026-12-09, default branch). Numbers that are my arithmetic, not a quoted line, are marked "derived".

---

## W21 — Relink search popover (figure 5)

Drawing: "⚠ 옛 규칙 (missing) · Relink" → search popover listing only the same kind.

Question: how is a broken reference re-pointed, and is the list filtered by type?

### Cases

1. **Godot — Fix Dependencies / Search Replacement** — https://raw.githubusercontent.com/godotengine/godot/master/editor/file_system/dependency_editor.cpp
   ```cpp
   54: static void _setup_search_file_dialog(EditorFileDialog *p_dialog, const String &p_file, const String &p_type) {
   55: 	p_dialog->set_title(vformat(TTR("Search Replacement For: %s"), p_file.get_file()));
   57: 	// Set directory to closest existing directory.
   58: 	p_dialog->set_current_dir(p_file.get_base_dir());
   60: 	p_dialog->clear_filters();
   62: 	ResourceLoader::get_recognized_extensions_for_type(p_type, &ext);
   64: 		p_dialog->add_filter("*." + E);
   ```
   The same helper serves both entry points: the per-row button (`_load_pressed`, line 113) and the missing-dependency dialog (`replacement_file_dialog`, line 1009). There is also a bulk "Fix Broken" button (line 392, `_fix_and_find` searches the whole filesystem for same-name candidates).
   → Re-pointing = a picker **filtered to the missing item's type**, titled with the missing item's name, opened near the old location.

2. **Home Assistant — entity picker type filter** — https://raw.githubusercontent.com/home-assistant/frontend/dev/src/components/entity/ha-entity-picker.ts
   ```ts
   95:    * Show entities from specific domains.
   99:   @property({ type: Array, attribute: "include-domains" })
   100:  public includeDomains?: string[];
   ```
   → The general-purpose reference picker is scoped by kind (domain) by the caller, not by the user.

3. **Unreal asset picker class filter** — no source found in this pass (doc not fetched). Not counted.

### Recommendation

**keep — kind-filtered picker (Godot `add_filter` by type; HA `include-domains`).** Optional refinement from Godot line 55: the popover header names what is being replaced, e.g. "Replace 옛 규칙 with…". A bulk "fix all by same name" (Godot "Fix Broken") is not needed for S25.

Confidence: **high** (two quoted sources agree on the filter; header wording is medium).

---

## W33 — Settings preset picker details (figure 4)

Drawing: popup None · ✓ Default (built-in) · separator · search field; matches bolded; grey path suffix; ~8 rows + scroll; render cap 100. Decision U10 ("presets only via search") is settled; this audits the numbers and the empty-query behaviour.

### Cases

1. **react-select — max menu height** — https://raw.githubusercontent.com/JedWatson/react-select/master/packages/react-select/src/Select.tsx
   ```ts
   304:   maxMenuHeight: 300,
   305:   minMenuHeight: 140,
   311:   noOptionsMessage: () => 'No options',
   ```
   Option padding (components/Option.tsx line 71): `padding: ${spacing.baseUnit * 2}px ${spacing.baseUnit * 3}px`, with `baseUnit = 4` (theme.ts line 27). Derived: 8 px top + 8 px bottom + one text line ≈ 36–38 px per row → 300 px ≈ **8 rows**, then the menu scrolls. The cap is a pixel height, not a row count.

2. **VS Code Quick Pick — list height** — https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/platform/quickinput/browser/quickInputController.ts and quickInputList.ts
   ```ts
   1053: let listHeight = this.dimension && this.dimension.height * 0.4;
   282:  return element.saneDetail ? 44 : 22;          // quickInputList.ts
   1392: Math.floor(maxHeight / 44) * 44                  // quickInputList.ts
   ```
   → Height = 40 % of the window, 22 px rows; not a fixed row count. Fits a full-window command palette, not a settings dropdown.

3. **Obsidian API — render cap** — https://raw.githubusercontent.com/obsidianmd/obsidian-api/master/obsidian.d.ts
   ```ts
   1152: export abstract class AbstractInputSuggest<T> extends PopoverSuggest<T> {
   1155:      * Limit to the number of elements rendered at once. Set to 0 to disable. Defaults to 100.
   1159:     limit: number;
   9638:      * The maximum number of suggestions to show.
   9648:     emptyStateText: string;
   7827:  * renderMatches(document.body, 'Hello, world', [[0, 5]]); // <span class="suggestion-highlight">Hello</span>, world
   ```
   → **100** is the documented default for an input-attached suggest popover (the same shape as our picker). `renderMatches` is the official match-highlight helper. `emptyStateText` = a no-results line.

4. **Templater FileSuggester (Obsidian plugin) — empty query** — https://raw.githubusercontent.com/SilentVoid13/Templater/master/src/settings/suggesters/FileSuggester.ts
   ```ts
   57:                 file.path.toLowerCase().includes(lowerCaseInputStr)
   63:         return files.slice(0, 1000);
   ```
   → An empty query matches every path (`includes("")` is true), so the list shows all files up to the cap. It searches the **path**, which is why a path is worth showing.

5. **Grafana DataSourcePicker — ordering, empty state** — https://raw.githubusercontent.com/grafana/grafana/main/public/app/features/datasources/components/picker/DataSourceList.tsx and utils.ts
   ```ts
   180: results.sort(buildDataSourceComparator(current, lookups));
   109: searchStatusMessage = t('data-source-picker.list.no-data-source-message', 'No data sources found');
   123: if (a.uid === currentUid) { return -1;           // utils.ts: current first, then favorites, then recent
   ```
   → Grafana pins the **current** item first (then favourites, recents); it does not pin built-ins under a separator. No source found for "fixed items + separator + search field" in one popup.

### Recommendation

- Visible rows: **keep ~8 rows + scroll — react-select default 300 px ≈ 8 rows (derived).** Express it as a max height, not a row count.
- Render cap: **keep 100 — Obsidian `AbstractInputSuggest.limit` "Defaults to 100".**
- Match bolding: **keep — Obsidian `renderMatches`.**
- Empty query: **change to: an empty query lists all presets (up to the cap), not nothing — Templater `includes("")`, Grafana list with empty search.** If the user's U10 means "presets appear only after typing", that departs from every case here; flag it for the user rather than draw it silently.
- No results line: plain text ("No presets found") — react-select "No options", Grafana "No data sources found".
- Fixed items + separator + search: **no source found — keep the user's settled layout (U10)**; nearest precedent is Grafana pinning the current item first.

Confidence: **high** for 100 cap, highlight, empty-query; **medium** for "8 rows" (pixel default quoted, row count derived); separator layout = no source.

---

## W34 — Settings row layout and description text (figure 4)

Drawing: title + grey description "Attached automatically to every new Claude or Codex agent…" + dropdown.

### Cases

1. **VS Code Settings editor row** — https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/preferences/browser/settingsTree.ts
   ```ts
   934: const titleElement = DOM.append(container, $('.setting-item-title'));
   941: const descriptionElement = DOM.append(container, $('.setting-item-description'));
   947: const valueElement = DOM.append(container, $('.setting-item-value'));
   948: const controlElement = DOM.append(valueElement, $('div.setting-item-control'));
   ```
   → Stacked: title, then description, then the control (dropdown) below. (Boolean rows, line 2070–2078, put the checkbox beside the description.)

2. **Home Assistant ha-settings-row** — https://raw.githubusercontent.com/home-assistant/frontend/dev/src/components/ha-settings-row.ts
   ```ts
   37: <slot name="heading"></slot>
   40: ? html`<span class="secondary"
   41:   ><slot name="description"></slot
   47: <div class="content">
   48:   <slot></slot>
   95: color: var(--secondary-text-color);
   ```
   → Heading + secondary-colour (grey) description on the left, control in a content slot on the right.

3. Description wording ("Claude or Codex" vs harness names) — **no source found**; this is a naming consistency issue (wt3 ADR-0448 harness rename), not a convention.

### Recommendation

**keep — title + grey description + dropdown (VS Code `setting-item-title/description/control`; HA `heading`/`description` with `--secondary-text-color`).** Either placement of the dropdown (below as VS Code, right as HA) is sourced; pick the one the rest of the app's settings use. **Change the text** to drop the harness list, e.g. "Attached automatically to every new agent." — no source found; reason is the harness rename, and a list of harness names goes stale.

Confidence: **high** for layout; wording = no source found (keep simplest).
