// ADR-0548 decision 7: the General tab of the settings slot (id `general`). Language writes the shell setting `ui.language`, the same write as the
//   bus `settings.set ui.language`; every window follows the setting live (`i18n/languageSetting.ts`), this row too.

import { useEffect, useState } from 'react'

import { settingsClient } from '../../../api/settingsClient'
import ContextMenu from '../../../components/ui/ContextMenu'
import { tagged, type Refusal } from '../../../components/ui/daemonWait'
import { SelectButton } from '../../../components/ui/Field'
import type { Rect } from '../../../components/ui/floatingPlacement'
import { useOpenerPress } from '../../../components/ui/openerPress'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { t, type Lang } from '../../../i18n'
import { LANGUAGE_SETTING_KEY } from '../../../i18n/languageSetting'
import { useLanguage } from '../../../i18n/react'
import { useSettingSend } from '../useSettingSend'

const LANGUAGES: readonly Lang[] = ['en', 'ko']

/** A language by its own name, so it is found by someone who does not read the current one. */
function nameOf(lang: string): string {
  return new Intl.DisplayNames([lang], { type: 'language' }).of(lang) ?? lang
}

/** The line of a language that was not written — in the row and in the leave prompt. */
const failureLine = (refusal: Refusal): string => t('settings.setFailed', { error: refusal.detail })

export default function GeneralTab() {
  useLanguage()
  // `undefined` = not received yet: nothing is claimed.
  //   A new object for every notice: two that end at the old value are still newer than what this row was answered.
  const [saved, setSaved] = useState(() => ({ value: settingsClient.get(LANGUAGE_SETTING_KEY) }))
  useEffect(
    () =>
      settingsClient.subscribe(changes => {
        for (const change of changes) if (change.key === LANGUAGE_SETTING_KEY) setSaved({ value: change.value })
      }),
    [],
  )
  const language = useSettingSend<{ language: string }>({
    saved: saved.value === undefined ? null : { language: saved.value },
    source: saved,
    // What is in force now, not what was asked for: the client keeps the newest of the answer and the notices (another window's change).
    send: async ({ language }) => {
      const answer = await tagged('language', () => settingsClient.set(LANGUAGE_SETTING_KEY, language!))
      return { language: settingsClient.get(LANGUAGE_SETTING_KEY) ?? answer.value }
    },
    failureLine,
  })
  const [list, setList] = useState<Rect | null>(null)
  const opener = useOpenerPress(list !== null)
  const shown = language.shown('language')
  const refusal = language.problem?.refusal
  return (
    <SettingsPage testId="settings-general">
      <SettingsGroup aria-label={t('settings.tabGeneral')}>
        <SettingsRow
          testId="settings-language"
          name={t('settings.language')}
          description={t('settings.languageLine')}
          error={refusal && failureLine(refusal)}
          control={ids => (
            <SelectButton
              testId="settings-language-select"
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
              {shown === undefined ? '—' : nameOf(shown)}
            </SelectButton>
          )}
        />
      </SettingsGroup>
      {list !== null && (
        <ContextMenu
          rect={list}
          markerPrefix="language"
          onClose={() => setList(null)}
          items={LANGUAGES.map(lang => ({
            id: lang,
            label: nameOf(lang),
            checked: lang === shown,
            onSelect: () => language.set({ language: lang }),
          }))}
        />
      )}
    </SettingsPage>
  )
}
