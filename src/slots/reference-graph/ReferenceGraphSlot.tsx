// Reference graph slot — the asset library's reference graph (ADR-0428). The body is only the title for now; it fetches no data.

import { t } from '../../i18n'

export default function ReferenceGraphSlot() {
  return (
    <div
      data-reference-graph-slot=""
      style={{
        height: '100%',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        color: 'var(--text-muted)',
        fontFamily: 'var(--font-ui)',
        fontSize: '12px',
      }}
    >
      {t('referenceGraph.title')}
    </div>
  )
}
