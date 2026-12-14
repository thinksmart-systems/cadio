import { readdirSync, statSync } from 'node:fs'
import { cloudflare } from '@cloudflare/vite-plugin'
import solid from '@solidjs/vite-plugin'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'

export default defineConfig({
  // ASSETS responses in the local Worker may omit Content-Length.
  define: {
    __FILM_BYTES__: JSON.stringify(Object.fromEntries(
      readdirSync('public/films').filter(f=>f.endsWith('.mp4')).map(f=>['/films/'+f,statSync('public/films/'+f).size])
    )),
  },
  plugins: [solid({ ssr: true }), tailwindcss(), cloudflare()],
  resolve: {
    dedupe: ['solid-js', '@solidjs/web', '@ui-sdk/core', '@ui-sdk/solid'],
  },
  build: {
    target: 'es2022',
  },
})
