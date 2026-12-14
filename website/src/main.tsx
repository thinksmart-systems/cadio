import { hydrate } from '@solidjs/web'

import './styles/app.css'
import { App } from './App'

const root = document.getElementById('root')
if (root) {
  hydrate(() => <App filmPage={location.pathname === '/film' || location.pathname === '/film/'}/>, root)
}
