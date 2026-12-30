// ADR-0548 decision 7: the General tab of the settings slot (id `general`). Language writes the shell setting `ui.language`, the same write as the
//   bus `settings.set ui.language`; every window follows the setting live (`i18n/languageSetting.ts`), this row too.
// ADR-0589: Default zoom writes `zoom.default` the same way; the shell moves the windows.

import { useEffect, useState } from 'react'

import { settingsClient } from '../../../api/settingsClient'
import ContextMenu from '../../../components/ui/ContextMenu'
import { tagged, type Refusal } from '../../../components/ui/daemonWait'
import { SelectButton } from '../../../components/ui/Field'
import type { Rect } from '../../../components/ui/floatingPlacement'
import { useOpenerPress } from '../../../components/ui/openerPress'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { isPhone } from '../../../device/phone'
import { t, type Lang } from '../../../i18n'
import { LANGUAGE_SETTING_KEY } from '../../../i18n/languageSetting'
import { useLanguage } from '../../../i18n/react'
import { areaChain } from '../../../keymap/areas'
import { useKeyLabels } from '../../../keymap/labels'
import { useSettingSend } from '../useSettingSend'

const LANGUAGES: readonly Lang[] = ['en', 'ko']

const ZOOM_SETTING_KEY = 'zoom.default'
/** The choices of `zoom.default` in percent (`src-tauri/src/settings/registry.rs`). */
const ZOOMS = ['58', '69', '83', '100', '120', '144', '173', '207', '249', '299'] as const

/** A language by its own name, so it is found by someone who does not read the current one. */
function nameOf(lang: string): string {
  return new Intl.DisplayNames([lang], { type: 'language' }).of(lang) ?? lang
}

/** The line of a setting that was not written — in the row and in the leave prompt. */
const failureLine = (refusal: Refusal): string => t('settings.setFailed', { error: refusal.detail })

interface ChoiceRowProps {
  settingKey: string
  /** Names the row in its test ids, its list and the log. */
  id: string
  name: string
  description: string
  choices: readonly string[]
  labelOf: (value: string) => string
}

/** A row whose value is one of a list, for a setting of the shell. */
function ChoiceRow({ settingKey, id, name, description, choices, labelOf }: ChoiceRowProps) {
  // `undefined` = not received yet: nothing is claimed.
  //   A new object for every notice: two that end at the old value are still newer than what this row was answered.
  const [saved, setSaved] = useState(() => ({ value: settingsClient.get(settingKey) }))
  useEffect(
    () =>
      settingsClient.subscribe(changes => {
        for (const change of changes) if (change.key === settingKey) setSaved({ value: change.value })
      }),
    [settingKey],
  )
  const setting = useSettingSend<{ value: string }>({
    saved: saved.value === undefined ? null : { value: saved.value },
    source: saved,
    // What is in force now, not what was asked for: the client keeps the newest of the answer and the notices (another window's change).
    send: async ({ value }) => {
      const answer = await tagged(id, () => settingsClient.set(settingKey, value!))
      return { value: settingsClient.get(settingKey) ?? answer.value }
    },
    failureLine,
  })
  const [list, setList] = useState<Rect | null>(null)
  const opener = useOpenerPress(list !== null)
  const shown = setting.shown('value')
  const refusal = setting.problem?.refusal
  return (
    <>
      <SettingsRow
        testId={`settings-${id}`}
        name={name}
        description={description}
        error={refusal && failureLine(refusal)}
        control={ids => (
          <SelectButton
            testId={`settings-${id}-select`}
            aria-haspopup="menu"
            aria-labelledby={ids.nameId}
            aria-describedby={ids.descriptionId}
            open={list !== null}
            disabled={shown === undefined}
            onPointerDown={opener.onPointerDown}
            onClick={e => {
              if (opener.closes(e)) return
              const { left, top, right, bottom } = e.currentTarget.getBoundingClientRect()
              setList({ left, top, right, bottom })
            }}
          >
            {shown === undefined ? '—' : labelOf(shown)}
          </SelectButton>
        )}
      />
      {list !== null && (
        <ContextMenu
          rect={list}
          markerPrefix={id}
          onClose={() => setList(null)}
          items={choices.map(value => ({
            id: value,
            label: labelOf(value),
            checked: value === shown,
            onSelect: () => setting.set({ value }),
          }))}
        />
      )}
    </>
  )
}

export default function GeneralTab() {
  useLanguage()
  const resetKey = useKeyLabels()('window.zoomReset', areaChain(null))
  return (
    <SettingsPage testId="settings-general">
      <SettingsGroup aria-label={t('settings.tabGeneral')}>
        <ChoiceRow
          settingKey={LANGUAGE_SETTING_KEY}
          id="language"
          name={t('settings.language')}
          description={t('settings.languageLine')}
          choices={LANGUAGES}
          labelOf={nameOf}
        />
        {/* A phone's window cannot be zoomed. */}
        {!isPhone() && (
          <ChoiceRow
            settingKey={ZOOM_SETTING_KEY}
            id="default-zoom"
            name={t('settings.defaultZoom')}
            description={resetKey === null ? t('settings.defaultZoomLineNoKey') : t('settings.defaultZoomLine', { key: resetKey })}
            choices={ZOOMS}
            labelOf={value => `${value}%`}
          />
        )}
      </SettingsGroup>
    </SettingsPage>
  )
}
