// The notices of this window's queue (`noticeQueue.ts`) in its bottom-right column. Importing it puts them there (`App`).

import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { registerColumnItem } from './BottomRightColumn'
import { dropNotice, useNoticeQueue } from './noticeQueue'
import { PassingNotice } from './PassingNotice'

function NoticeStack() {
  useLanguage()
  return useNoticeQueue(s => s.notices).map(({ severity, words, revision }) => (
    <PassingNotice key={words} severity={severity} revision={revision} onClose={() => dropNotice(words)}>
      {t(words)}
    </PassingNotice>
  ))
}

registerColumnItem({ id: 'notices', order: 20, render: () => <NoticeStack /> })
