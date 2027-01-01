// What the shared popup says now (`../noticeQueue.ts`), for the tests of a screen that does not draw it.

import { t } from '../../../i18n'
import { useNoticeQueue } from '../noticeQueue'

/** The words raised in this window and not gone yet, in the language in use, oldest first. */
export const raised = (): string[] => useNoticeQueue.getState().notices.map(notice => t(notice.words))

/** Nothing raised: for a `beforeEach`. */
export const forgetNotices = (): void => useNoticeQueue.setState({ notices: [] })
