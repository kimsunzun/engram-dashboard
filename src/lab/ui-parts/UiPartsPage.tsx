// Every shared UI part in every state on one page, to look at the three themes by eye. Made-up data; nothing here reaches the daemon.

import { useState, type ReactNode } from 'react'
import { Lock, Network, Trash2, X } from 'lucide-react'

import { Button, IconButton, TextLink } from '../../components/ui/Button'
import { Chip } from '../../components/ui/Chip'
import ContextMenu, { type ContextMenuItem } from '../../components/ui/ContextMenu'
import { Checkbox, SearchField, SelectButton, TextArea, TextField } from '../../components/ui/Field'
import { PopupFrame, PopupSurface } from '../../components/ui/PopupSurface'
import { RowMenu } from '../../components/ui/RowMenu'
import { SettingsGroup, SettingsPage, SettingsRow, SettingsTabs } from '../../components/ui/SettingsParts'
import { Switch } from '../../components/ui/Switch'

const THEMES = ['dark', 'light', 'e-ink']
const ID = '30ef c995 8925 2006 2cd7 9a8a c63a 682c a5c9 f191 65ff d2cf 0aa4 c2bd b4f9 03ba'
const nothing = () => {}

const ROW_ITEMS: ContextMenuItem[] = [
  { id: 'edit', label: 'Edit…' },
  { id: 'copy', label: 'Copy ID', keyLabel: 'Ctrl+C' },
  { id: 'off', label: 'Not now', disabled: true },
  { id: 'remove', label: 'Remove…', danger: true, separatorBefore: true },
]
const MENU_ITEMS: ContextMenuItem[] = [
  { id: 'new', label: 'New content', children: ROW_ITEMS },
  { id: 'on', label: 'Shown', checked: true },
  { id: 'unchecked', label: 'Hidden', checked: false },
  ...ROW_ITEMS,
]

function Sample({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section style={{ margin: '0 0 22px' }}>
      <h2 style={{ margin: '0 0 8px', fontSize: 14, fontWeight: 600 }}>{title}</h2>
      <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 12 }}>{children}</div>
    </section>
  )
}

/** Each button in each state — drawn on the page, in a dialog and in a selected row, where the fill differs. */
function Buttons() {
  return (
    <>
      <Button onClick={nothing}>Ordinary</Button>
      <Button danger>Remove</Button>
      <Button disabled title="Turn on External direct connection first">
        Off
      </Button>
      <Button busy>Saving…</Button>
      <Button kind="main">Main</Button>
      <Button kind="main" danger>
        Remove
      </Button>
      <Button kind="main" disabled>
        Off
      </Button>
      <Button danger disabled>
        Off, red
      </Button>
      <Button kind="main" danger disabled>
        Off, red main
      </Button>
      <Button kind="main" danger busy>
        Removing…
      </Button>
      <Button kind="main" busy>
        Saving…
      </Button>
      <Button small>Small</Button>
      <Button small busy>
        Small
      </Button>
      <Button small>
        <Network aria-hidden /> Graph
      </Button>
      <TextLink>Don't save</TextLink>
      <TextLink disabled>Don't save</TextLink>
      <IconButton label="Remove">
        <Trash2 aria-hidden />
      </IconButton>
      <IconButton label="Close" small>
        <X aria-hidden />
      </IconButton>
      <IconButton label="Lock" small disabled>
        <Lock aria-hidden />
      </IconButton>
    </>
  )
}

function Fields() {
  const [text, setText] = useState('laptop')
  const [query, setQuery] = useState('rules')
  const [checked, setChecked] = useState(true)
  return (
    <>
      <TextField label="Name" help="Used in the list and in mail addresses." value={text} onChange={e => setText(e.target.value)} />
      <TextArea label="ID" mono defaultValue={ID} />
      <TextArea label="ID" mono error="Not a valid ID. Paste all 64 digits." defaultValue="30ef c995 8925" />
      <TextField label="Address" placeholder="host:port" />
      <TextField label="Address (off)" disabled help="Turn on External direct connection to use an address." defaultValue="192.168.0.7:47120" />
      <div style={{ display: 'flex', flexDirection: 'column', gap: 10, marginTop: 16 }}>
        <SearchField label="Search presets" value={query} onChange={setQuery} />
        <SearchField label="Search presets" small value="" onChange={nothing} />
        <SearchField label="Search presets" disabled value="Unavailable" onChange={nothing} />
        <SelectButton open={false} aria-label="Preset">
          Default (built-in)
        </SelectButton>
        <Checkbox checked={checked} onChange={setChecked}>
          Do not ask me again
        </Checkbox>
        <Checkbox checked={false} onChange={nothing}>
          Unchecked
        </Checkbox>
        <Checkbox checked disabled onChange={nothing}>
          Fixed
        </Checkbox>
      </div>
    </>
  )
}

function Settings() {
  const [tab, setTab] = useState('pc')
  const [on, setOn] = useState(true)
  return (
    <div style={{ display: 'flex', border: '1px solid var(--border)' }}>
      <SettingsTabs
        label="Settings"
        tabs={[
          { id: 'general', title: 'General' },
          { id: 'pc', title: 'PC connection' },
          { id: 'soon', title: 'Shortcuts', disabled: true, note: 'Coming soon' },
        ]}
        selected={tab}
        onSelect={setTab}
        tabId={id => `lab-tab-${id}`}
        panelId="lab-panel"
      />
      <SettingsPage id="lab-panel" role="tabpanel" aria-labelledby={`lab-tab-${tab}`}>
        <SettingsGroup aria-label="Connection">
          <SettingsRow
            name="Connect with other PCs"
            description="Exchanges mail and the agent list with your other PCs"
            control={ids => <Switch checked={on} onChange={setOn} aria-labelledby={ids.nameId} aria-describedby={ids.descriptionId} />}
          />
        </SettingsGroup>
        <SettingsGroup title="This PC" note="A line about the whole group.">
          <SettingsRow
            name="Name"
            description="Other PCs show this name"
            control={ids => <TextField aria-labelledby={ids.nameId} defaultValue="desk-home" />}
          />
          <SettingsRow name="New ID key" description="Every other PC has to add this PC again" control={<Button>Create…</Button>} />
        </SettingsGroup>
        <SettingsGroup title="Other PCs" action={<Button>Add PC</Button>}>
          <SettingsRow name="laptop" description="Connected" control={<RowMenu items={ROW_ITEMS} label="More actions for laptop" />} />
          <SettingsRow
            name="living-room"
            description="Wants to connect to this PC"
            control={
              <>
                <Button>Ignore</Button>
                <Button kind="main">Add</Button>
              </>
            }
          />
          <SettingsRow
            name="Relay server"
            description="Needed when the other PC or phone is on another network."
            error="Engram did not answer in time."
            control={ids => <Switch checked={false} onChange={nothing} aria-labelledby={ids.nameId} />}
            field={{
              label: 'Server address',
              help: 'Leave empty to use the default server.',
              input: props => <TextField {...props} placeholder="Default (n0)" />,
            }}
          />
          <SettingsRow
            name="Preset attached to new agents"
            control={ids => (
              <SelectButton open={false} aria-labelledby={ids.nameId}>
                A preset with a long name that is cut
              </SelectButton>
            )}
          />
        </SettingsGroup>
      </SettingsPage>
    </div>
  )
}

export function UiPartsPage({ menusOpen }: { menusOpen: boolean }) {
  const [chip, setChip] = useState(true)
  const [popup, setPopup] = useState(menusOpen)
  const [menu, setMenu] = useState(menusOpen)
  return (
    <main style={{ height: '100vh', overflow: 'auto', boxSizing: 'border-box', padding: 24, color: 'var(--text)', fontFamily: 'var(--font-ui)', fontSize: 13 }}>
      <Sample title="Theme">
        {THEMES.map(theme => (
          <Button key={theme} onClick={() => (document.documentElement.dataset.theme = theme)}>
            {theme}
          </Button>
        ))}
        <Button onClick={() => setMenu(true)}>Open the menu</Button>
        <Button onClick={() => setPopup(open => !open)}>Popup</Button>
      </Sample>
      <Sample title="On the page">
        <Buttons />
      </Sample>
      <Sample title="In a selected row">
        <div className="row-selected" style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 12, padding: 8, borderRadius: 6 }}>
          <span>Selected row</span>
          <Buttons />
          <Chip onClick={nothing}>all</Chip>
          <Chip onClick={nothing} selected>
            on
          </Chip>
          <Switch checked aria-label="On" onChange={nothing} />
          <Switch checked={false} aria-label="Off" onChange={nothing} />
          <Checkbox checked onChange={nothing}>
            Checked
          </Checkbox>
          <Checkbox checked={false} onChange={nothing}>
            Unchecked
          </Checkbox>
          <TextField width={140} aria-label="Rename" defaultValue="builder" />
        </div>
      </Sample>
      <Sample title="In a dialog">
        {/* The dialog's own frame is `Modal`'s; this box only stands for its surface. */}
        <PopupFrame role="group" aria-modal style={{ width: 460, padding: '20px 22px 18px' }}>
          <Fields />
          <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'flex-end', gap: 8, marginTop: 22 }}>
            <Buttons />
          </div>
        </PopupFrame>
      </Sample>
      <Sample title="Switch and chip">
        <Switch checked aria-label="On" onChange={nothing} />
        <Switch checked={false} aria-label="Off" onChange={nothing} />
        <Switch checked disabled aria-label="On, unavailable" onChange={nothing} />
        <Switch checked={false} disabled aria-label="Off, unavailable" onChange={nothing} />
        <Chip>claude</Chip>
        <Chip small>codex</Chip>
        <Chip onClick={() => setChip(on => !on)} selected={chip}>
          On or off
        </Chip>
        <Chip small onClick={nothing} aria-haspopup="menu">
          Opens a menu
        </Chip>
        <Chip onClick={nothing} disabled>
          Off
        </Chip>
        <Chip onClick={nothing} selected disabled>
          On, off
        </Chip>
      </Sample>
      <Settings />
      {popup && (
        <PopupSurface closing="own" anchor={{ kind: 'point', x: 900, y: 60 }} role="dialog" aria-label="Popup" style={{ padding: 12 }}>
          A popup <Button small>Button</Button>
        </PopupSurface>
      )}
      {menu && <ContextMenu x={900} y={120} items={MENU_ITEMS} onClose={() => setMenu(false)} />}
    </main>
  )
}
