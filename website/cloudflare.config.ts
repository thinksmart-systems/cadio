import { bindings, defineConfig } from 'cf/config'

export default defineConfig({
  accountId: 'b96556986b5109d88eb943aef8a7fa6d',
  worker: {
    name: 'cadio-website',
    entrypoint: './worker/index.js',
    compatibilityDate: '2026-11-24',
    env: {
      ASSETS: bindings.assets(),
    },
    assets: {
      runWorkerFirst: [
        '/',
        '/index.html',
        '/app',
        '/app/*',
        '/film',
        '/film/',
        '/films/*',
        '/_i18n/*',
        '/install.sh',
        '/install.ps1',
      ],
    },
    domains: ['usecad.io', 'www.usecad.io', 'cadio.thinksmart.systems'],
  },
})
