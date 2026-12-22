# S25 re-audit, branch A: preset editor rows and attribute editing

| Item | Value |
|---|---|
| Status | light · 2026-12-09 · feeds S25 spec-brief re-audit branch A |
| Items | W17, W18, W19, W20, W22, W23, W24 (from the re-audit WEAK list), plus "Editor header (already decided)" |
| Method | Shallow sparse clones of the source repos at the commits below, then grep and line reads. Every quote below is copied from a file at that commit. One official doc page (Unity Manual) fetched directly. |
| Commits | grafana/grafana@30591c5f · home-assistant/frontend@1a84bbf5 · n8n-io/n8n@366ea09a · node-red/node-red@74e5baae · microsoft/vscode@e61ebee0 · primer/react@98124532 |
| Not reached | IntelliJ, Godot (raw path 404), Linear (closed source). GitHub code search hit its rate limit, so files were found by cloning. |

Paths are repo-relative at the listed commit (`https://github.com/<repo>/blob/<sha>/<path>`).

---

## Editor header (already decided): [Undo][Redo] then [Save], right-aligned

**Grafana (dashboard-scene).** `public/app/features/dashboard-scene/scene/DashboardControls.tsx` L390-391. The history controls render right before Save:
```
      <DashboardEditHistoryControls dashboard={dashboard} />
      {showSaveButton && <SaveDashboard dashboard={dashboard} />}
```
`.../scene/new-toolbar/actions/DashboardEditHistoryControls.tsx`: one icon-only ButtonGroup, buttons disabled (not hidden) when the stack is empty, and the comment that names undo as the way back to the saved state:
```
  // history in Agent editing too, where Undo is the way back to the saved version.
    <ButtonGroup ...>
      <UndoButton dashboard={dashboard} />
      <RedoButton dashboard={dashboard} />
      icon="corner-up-left"
      disabled={history ? !historyState.undo : undoStack.length === 0}
```
`.../new-toolbar/actions/SaveDashboard.tsx` L21, L145-148. Save is accented only when dirty:
```
  const isDirty = dashboard.state.isDirty || savesPendingChanges(dashboard);
      tooltip={t('dashboard.toolbar.new.save-dashboard.tooltip', 'Save changes')}
      variant={isDirty ? 'primary' : 'secondary'}
```

**Home Assistant.** `src/panels/config/automation/ha-automation-editor.ts`. Undo and redo are icon buttons in the subpage toolbar, disabled when there is nothing to undo, with the shortcut in the tooltip (L260-288):
```
                  slot="toolbar-icon"
                  .label=${this.hass.localize("ui.common.undo")}
                  .path=${mdiUndo}
                  .disabled=${!this._undoRedoController.canUndo}
                <ha-tooltip placement="bottom" for="button-undo">
```
Save is a floating action button that carries a `dirty` class (L662-666), and leaving with changes asks first (`PreventUnsavedMixin`, `confirmUnsavedChanged`, L71 / L898):
```
                      slot="fab"
                      class=${this.isDirtyState ? "dirty" : ""}
                      @click=${this._handleSaveAutomation}
```
(The "75 steps" figure in the decisions note was **not re-verified**: the controller file was not checked out.)

**n8n.** `packages/frontend/editor-ui/src/app/components/SaveButton.vue`. Save shows a "Saved" label when clean and the button only when dirty, with a Cmd/Ctrl+S tooltip:
```
		<span v-if="saved" :class="$style.saved" @click.prevent.stop>{{
			i18n.baseText('saveButton.saved')
				:shortcut="{ keys: ['s'], metaKey: true }"
```
`.../src/app/composables/useHistoryHelper.ts` L121-142. Editor-wide Ctrl+Z, with Shift for redo:
```
		const undoKeysPressed = isCtrlKeyPressed(event) && event.key.toLowerCase() === 'z';
		if (undoKeysPressed) {
				void redo();
				void undo();
```

**Node-RED.** `packages/node_modules/@node-red/editor-client/src/js/keymap.json` L31-32 (the deploy key is `"ctrl-d": "core:deploy-flows"`, L6):
```
        "ctrl-z": "core:undo",
        "ctrl-y": "core:redo"
```

**Reading.** In Grafana, history controls come right before Save, both as one toolbar row (source order). Home Assistant puts undo/redo in the header toolbar and Save in a FAB, so the order holds only in Grafana. Every case disables undo/redo instead of hiding them, and accents Save only when dirty (Grafana `primary`/`secondary`, HA `dirty`, n8n "Saved"). **Keep the decided header. Confidence high.**

---

## W17: header metadata text ("Used by 2 agents", "codex · terminal")

**Grafana library panel.** `public/app/features/library-panels/components/LibraryPanelInfo/LibraryPanelInfo.tsx`: the usage count is a line of small secondary text next to "Last edited":
```
          i18nKey="library-panels.library-panel-info.usage-count"
            defaultValue_other: 'Used on {{count}} dashboards',
    libraryPanelInfo: css({
      color: theme.colors.text.secondary,
      fontSize: theme.typography.bodySmall.fontSize,
```
**Node-RED config node.** `.../editor-client/src/js/ui/editor.js` L1459-1462 and L1520-1521. The config-node edit tray shows a user icon plus a count in its footer. A click lists the users, and the tooltip spells out the count:
```
                        $('<button type="button" class="red-ui-button"><i class="fa fa-user"></i><span id="red-ui-editor-config-user-count"></span></button>').on('click', function() {
                            RED.sidebar.info.outliner.search('uses:'+editing_config_node.id)
                            RED.popover.tooltip($("#red-ui-editor-config-user-count").parent(), function() { return RED._('editor.nodesUse',{count:editing_config_node.users.length})});
```
`locales/en-US/editor.json` L477-478: `"nodesUse": "__count__ node uses this config"`, `"nodesUse_plural": "__count__ nodes use this config"`. The same badge appears on outliner rows (`tab-info-outliner.js` L211-216) and config-sidebar rows (`tab-config.js` L175-184, where unused nodes get `red-ui-palette-node-config-unused`).

**Harness · mode text in the agent header:** no source found.

**Recommendation.** Keep "Used by 2 agents" as small secondary text in the header (Grafana). Making it clickable to list the agents is backed by Node-RED (click → search `uses:`). For "codex · terminal": no source found, so keep the simplest form, plain secondary text. **Confidence: high (usage count) · low (harness · mode).**

---

## W18: problem list at the top of the editor, jump, flash, inline marker

**Home Assistant.** `ha-automation-editor.ts` L537-538. Editor-level problems are `ha-alert` elements in a dedicated `alerts` slot above the content, for example the unavailable error:
```
                              <div class="alert-wrapper" slot="alerts">
                                ${this._renderDeprecatedMigratedAlert()}
                                    ? html`<ha-alert
                                        alert-type="error"
```
Row-level problems show inside the row itself (`action/ha-automation-action-row.ts` L743-747 → `ha-automation-editor-warning.ts`, a warning `ha-alert` with a `<ul>` of messages):
```
                ${this.warnings.map((warning) => html`<li>${warning}</li>`)}
```
**Node-RED deploy.** The deploy confirm lists the problem nodes, capped at 5, with a search button (`editor.json` L370, L356; `deploy.js` L298-303):
```
            "improperlyConfigured": "The workspace contains some nodes that are not properly configured:",
        "invalidNodesButton": "Search for invalid nodes",
            list.push(RED._("deploy.confirm.plusNMore",{count:remainder}));
```
Revealing a node scrolls it into view and **flashes** it (`ui/view.js` L7913-7918, L7436-7442; the flash clears after 8100 ms):
```
                        if (triggerHighlight !== false) {
                            flashNode(node);
        node.__flashTimer = setTimeout(function(n) {
```
**n8n.** Problems sit on the item: a canvas node issue icon with an "Issues:" tooltip list (`CanvasNodeStatusIcons.vue` L189-200), and the same pattern next to the parameter in the node detail view (`ParameterIssues.vue`, `icon="triangle-alert"`).
**VS Code settings editor.** The validation message is inline under the setting: `settingsTree.ts` L1790 `DOM.append(common.containerElement, $('.setting-item-validation-message'))`.
**Grafana panel.** `packages/grafana-ui/src/components/PanelChrome/PanelStatus.tsx` (main): one status icon per panel, top severity, with a Toggletip that lists `items` ("Structured list of errors and notices to show in the status popover").

**Recommendation.** Keep the top list for editor-level problems (HA alerts slot, Node-RED list) and keep the inline mark on the row itself (HA row warning, n8n, VS Code settings). Keep jump plus flash (Node-RED `flashNode`). Cap a long list with "+N more" (Node-RED caps at 5). The row text form "<name> — <problem>" has no source. **Confidence: high for placement and flash · low for row text.**

---

## W19: skipped-row ⚠ explained by a tooltip

**n8n.** `CanvasNodeStatusIcons.vue` L193-199. The warning icon is the tooltip trigger, with a delay and a titled list:
```
		<N8nTooltip :show-after="500" placement="bottom">
				<TitledList
					:title="i18n.baseText(needsCredentialSetup ? 'node.setupRequired' : 'node.issues')"
			<N8nIcon :icon="needsCredentialSetup ? 'key-round' : 'node-validation-error'" :size="size" />
```
**Home Assistant row icons.** `ha-automation-action-row.ts` L460-484. The note icon is made focusable for its tooltip (`tabindex="0"`), while the continue-on-error icon is not:
```
                  tabindex="0"
                  class="note-indicator"
                ><ha-tooltip for="note-icon"
                  .path=${mdiAlertCircleCheck}
                <ha-tooltip for="svg-icon">
```
**Primer Tooltip.** `packages/react/src/TooltipV2/Tooltip.tsx` L294-295. The component warns when its trigger is not interactive:
```
        'The `Tooltip` component expects a single React element that contains interactive content. Consider using a `<button>` or equivalent interactive element instead.',
```
**Wording:** no source found for "Not found — skipped at launch". n8n words it as a titled list, "Issues:" plus the messages.

**Recommendation.** Keep icon plus tooltip, but make the ⚠ focusable (`tabindex="0"`, as on HA's note-indicator), so keyboard users reach it and Primer's rule holds. The ⚠ row in the top problem list (W18) carries the same text where it is always visible. No source found for the words, so keep the simplest form: "Not found — skipped at launch". **Confidence: medium-high (affordance) · low (wording).**

---

## W20: badge on a collapsed nested preset row ("▸ 공용 규칙 [1]")

**VS Code problem decorations.** `src/vs/workbench/contrib/markers/browser/markersFileDecorations.ts` L45-51. The **item that owns** the problems gets a count letter, capped at 9+, coloured by the worst severity:
```
			bubble: true,
			tooltip: markers.length === 1 ? localize('tooltip.1', "1 problem in this file") : localize('tooltip.N', "{0} problems in this file", markers.length),
			letter: markers.length < 10 ? markers.length.toString() : '9+',
			color: first.severity === MarkerSeverity.Error ? listErrorForeground : listWarningForeground,
```
**Ancestors** that only contain such items get no count. They get a faint glyph and a generic tooltip (`services/decorations/browser/decorationsService.ts` L120-121, L202-205):
```
				`content: "\uea71"; color: ${color}; font-family: codicon; font-size: 14px; margin-right: 14px; opacity: 0.4;`,
			// show items from its children only
			tooltip = localize('bubbleTitle', "Contains emphasized items");
```
**Grafana PanelStatus** (see W18). A container with many problems shows one icon for the top severity (`getTopSeverity(items)`, `getSeverityIcon`), and the list sits in the popover.
**IntelliJ, Godot:** no source reached.

**Recommendation.** Change to an uncounted severity mark (⛔ or ⚠ in the error or warning colour) on the collapsed nested row, with a tooltip such as "Contains 1 blocking problem". This follows VS Code ancestor bubbles and Grafana top-severity icons: containers show presence and severity, not a count. If a count is kept, cap it at "9+" (VS Code). **Confidence: high.**

---

## W22: chip on restricted rows opens a checkbox popover with "All harnesses"

**Primer SelectPanel.** `packages/react/src/SelectPanel/SelectPanel.tsx`. An array `selected` makes it multi-select (checkboxes). The anchor text joins the chosen names, with a placeholder when none are chosen:
```
  selected: ItemInput[]
            selectionVariant={isSingleSelectModal ? 'radio' : isMultiSelectVariant(selected) ? 'multiple' : 'single'}
    const selectedValueText = selectedItems.length ? selectedItems.map(item => item.text).join(', ') : placeholder
```
A built-in "Select all" checkbox, which goes indeterminate when only some items are chosen (`SelectPanel.docs.json` L155 `"showSelectAll"`; `SelectPanel.test.tsx` L1697, L1742):
```
        await expect.element(page.getByRole('checkbox', {name: 'Select all'})).toBeInTheDocument()
      it('should update Select All checkbox to indeterminate state when some items (but not all) are selected', async () => {
```
**Unity Plugin Inspector** (official doc, https://docs.unity.com/en-us/engine/current/manual/programming-environment/plug-ins/plug-in-inspector): "**Any Platform** Allows the plug-in to work with any platforms, including those that aren't installed yet. If selected, this option changes the following individual platform selections from include to exclude logic."
**Row-level chip as the trigger:** no source found. Primer's anchor is a button, and the cases above edit the value from a field, not from a chip on a list row.

**Recommendation.** Keep the chip-to-checkbox-popover. Write the chip text as the chosen harness names joined with ", " (Primer anchor text). On "All harnesses" at the top: Primer's "Select all" ticks every listed item, while the decided meaning (empty = all, future harnesses too) matches Unity "Any Platform". So keep the label "All harnesses" and make it a separate checkbox that clears the list, not a Primer-style select-all. **Confidence: high (popover, multi-select, chip text, "all" semantics) · low (a chip on a row as the trigger).**

---

## W23: "All harnesses" chip revealed on hover or focus for unrestricted rows

**VS Code custom tree views.** `src/vs/workbench/browser/parts/views/media/views.css` L245-258. Row actions are hidden at rest and shown on hover, selection or focus:
```
.customview-tree .monaco-list .monaco-list-row .custom-view-tree-node-item .actions {
	display: none;
.customview-tree .monaco-list .monaco-list-row:is(:hover, .hovered) .custom-view-tree-node-item .actions,
.customview-tree .monaco-list .monaco-list-row.selected .custom-view-tree-node-item .actions,
.customview-tree .monaco-list .monaco-list-row.focused .custom-view-tree-node-item .actions {
	display: block;
```
**n8n canvas node toolbar.** `.../canvas/components/elements/nodes/CanvasNodeToolbar.vue` L81-86: `const isHovered = ref(false);` and `[$style.forceVisible]: isHovered.value || isStickyColorSelectorOpen.value`. The toolbar is forced visible while hovered, or while its own popover is open.

**Caveat:** both reveal **action buttons**. No source shows an attribute value or chip that appears only on hover.

**Recommendation.** Keep the reveal, and add the third trigger VS Code uses: show it on hover, **keyboard focus and selected row**. While its popover is open it stays visible (n8n `forceVisible`). **Confidence: high (the reveal pattern) · medium (applying it to an attribute chip).**

---

## W24: right-click "Harness ▸" submenu with checkable items as a secondary path

**VS Code status bar.** `src/vs/workbench/browser/parts/statusbar/statusbarPart.ts` L686-701 and `statusbarActions.ts` L22-27. The context menu lists one checkable item per entry, so a multi-value set (visible entries) is edited through checkmarks:
```
		// Show an entry per known status entry
				actions.push(new ToggleStatusbarEntryVisibilityAction(entry.id, entry.name, this.viewModel));
export class ToggleStatusbarEntryVisibilityAction extends Action {
		this.checked = !model.isHidden(id);
```
**VS Code activity / composite bar.** `src/vs/workbench/browser/parts/compositeBar.ts` L677-692. One `checked` item per view container toggles its pin, and the last pinned item cannot be unchecked:
```
				return toAction({
					label: this.getAction(id).label || name || id,
					checked: isPinned,
					enabled: activityAction.enabled && (!isPinned || this.getPinnedCompositeIds().length > 1),
```
**Caveat:** in both, the menu opens on the container (the bar) and edits which of its children show. No case found where a **per-row** attribute is set from that row's context submenu.

**Recommendation.** Keep the submenu as a secondary path: one checked item per harness, plus "All harnesses" on top, separated. A checkable context-menu list for a multi-value set is VS Code practice. **Confidence: medium-high (control form) · low (per-row placement).**

---

## Summary

| id | recommendation | confidence |
|---|---|---|
| Header | keep [↶][↷][Save], undo/redo disabled when empty, Save accent when dirty (Grafana DashboardControls order) | high |
| W17 | keep "Used by N agents" as small secondary text, optionally click → list users (Grafana, Node-RED); harness · mode text: no source found, keep plain secondary text | high / low |
| W18 | keep top list + inline row mark + jump-and-flash; cap with "+N more" (HA alerts slot, Node-RED deploy list + flashNode, n8n, VS Code settings) | high (row text low) |
| W19 | keep ⚠ + tooltip but make the icon focusable (HA tabindex, Primer rule); wording: no source | medium-high / low |
| W20 | change to an uncounted severity mark + "Contains …" tooltip on the collapsed nested row (VS Code bubble, Grafana top severity) | high |
| W22 | keep chip → checkbox popover; chip text = names joined ", "; "All harnesses" = Unity Any Platform, not Primer select-all; chip on a row as the trigger has no source | high / low |
| W23 | keep hover reveal, add focus + selected and stay visible while the popover is open (VS Code views.css, n8n toolbar) | high / medium |
| W24 | keep as secondary path with checked items per harness (VS Code status bar / composite bar menus) | medium-high |
