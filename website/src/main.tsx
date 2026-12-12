import { hydrate } from '@solidjs/web'

import './styles/studio.css'
import { App } from './App'

const root = document.getElementById('root')
if (root) {
  hydrate(() => <App />, root)
}
