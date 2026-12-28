// The entry of the UI parts lab page: `npx vite`, then /src/lab/ui-parts/index.html (`?theme=dark|light|e-ink`, `&menu` opens the menus).
// It does not ship: the build takes only the root `index.html`.

import { createRoot } from 'react-dom/client'

import '../../index.css'
import { UiPartsPage } from './UiPartsPage'

const query = new URLSearchParams(location.search)
document.documentElement.dataset.theme = query.get('theme') ?? 'dark'
createRoot(document.getElementById('root')!).render(<UiPartsPage menusOpen={query.has('menu')} />)
