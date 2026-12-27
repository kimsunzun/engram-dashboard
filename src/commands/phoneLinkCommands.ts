// The commands of a phone's own settings (`api/phoneLink.ts`), one surface for its page and the LLM (`window.__engramCmd`): which PC it uses, its ID, its
//   connection methods. How the connection stands and a new try are `connection.status` and `connection.reconnect`, as on a PC.
// ★No `help`★: a phone registers no command names (ADR-0553), and they have to work while no PC is connected.
// ★Not `humanOnly`★: nothing here lets anyone into a PC — that is done at the PC, by a person.

import { phoneLink } from '../api/phoneLink'
import { isPhone } from '../device/phone'
import { t } from '../i18n'
import { changePhoneLink, changePhoneMethods, usePhoneLinkStore } from '../store/phoneLinkStore'
import { register, type CommandArgs } from './registry'

function text(args: CommandArgs | undefined, key: string, cmd: string): string | undefined {
  const value = args?.[key]
  if (value === undefined) return undefined
  if (typeof value !== 'string') throw new Error(`[${cmd}] ${key} must be a string`)
  return value
}

function flag(args: CommandArgs | undefined, key: string, cmd: string): boolean | undefined {
  const value = args?.[key]
  if (value === undefined) return undefined
  if (typeof value !== 'boolean') throw new Error(`[${cmd}] ${key} must be a boolean`)
  return value
}

export function registerPhoneLinkCommands(): void {
  const category = 'phoneLink'

  register({
    id: 'phoneLink.status',
    title: () => t('phone.statusCmd'),
    category,
    run: () => changePhoneLink(phoneLink.state),
  })

  // What is left out keeps its value; for a PC with another ID there is nothing to keep but the ID end as its name.
  register({
    id: 'phoneLink.setPc',
    title: () => t('phone.setPcCmd'),
    category,
    run: async args => {
      const cmd = 'phoneLink.setPc'
      const now = usePhoneLinkStore.getState().link?.pc ?? null
      const id = text(args, 'id', cmd) ?? now?.id
      if (id === undefined) throw new Error(`[${cmd}] id required: no PC is added`)
      // As the shell reads it: in groups, in either case.
      const digits = id.replace(/\s/g, '').toLowerCase()
      const same = now !== null && now.id === digits
      return changePhoneLink(() =>
        phoneLink.setPc({
          id,
          name: text(args, 'name', cmd) ?? (same ? now.name : digits.slice(-8)),
          address: text(args, 'address', cmd) ?? (same ? (now.address ?? '') : ''),
        }),
      )
    },
  })

  register({
    id: 'phoneLink.removePc',
    title: () => t('phone.removePcCmd'),
    category,
    run: () => changePhoneLink(phoneLink.removePc),
  })

  register({
    id: 'phoneLink.askAgain',
    title: () => t('phone.askAgainCmd'),
    category,
    run: () => changePhoneLink(phoneLink.askAgain),
  })

  register({
    id: 'phoneLink.newId',
    title: () => t('phone.newIdCmd'),
    category,
    run: () => changePhoneLink(phoneLink.newId),
  })

  // `relay` = `default` or a URL.
  register({
    id: 'phoneLink.setMethods',
    title: () => t('phone.setMethodsCmd'),
    category,
    run: args => {
      const cmd = 'phoneLink.setMethods'
      const lan = flag(args, 'lan', cmd)
      const relay_on = flag(args, 'relay_on', cmd)
      const relay = text(args, 'relay', cmd)
      return changePhoneMethods({
        ...(lan !== undefined && { lan }),
        ...(relay_on !== undefined && { relay_on }),
        ...(relay !== undefined && { relay }),
      })
    },
  })
}

if (isPhone()) registerPhoneLinkCommands()
