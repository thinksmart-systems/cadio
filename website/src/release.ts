import { createSignal, onSettled } from 'solid-js'
import { REPO_URL } from './i18n.ts'

export const releases = REPO_URL + '/releases'
const mac = 'aarch64-apple-darwin'
const linux = 'x86_64-unknown-linux-gnu'

interface Manifest {
  schema_version?: number
  product?: string
  channel?: string
  version?: string
  targets?: Record<string, { url?: string; sha256?: string; signed?: boolean; notarized?: boolean }>
}

export function betaRelease(data: Manifest) {
  const version = data.version
  if (data.schema_version !== 1 || data.product !== 'cadio' || data.channel !== 'beta' ||
      typeof version !== 'string' || !/^\d+\.\d+\.\d+-beta\.\d+(?:\.\d+)?$/.test(version)) return
  const base = releases + '/download/v' + version + '/cadio-' + version + '-'
  const apple = data.targets?.[mac]
  const gnu = data.targets?.[linux]
  const hasChecksum = (value: unknown) => typeof value === 'string' && /^[a-f0-9]{64}$/.test(value)
  return {
    version,
    notes: releases + '/tag/v' + version,
    mac: apple?.signed === true && apple.notarized === true &&
      hasChecksum(apple.sha256) && apple.url === base + mac + '.zip' ? apple.url : undefined,
    linux: gnu?.url === base + linux + '.tar.gz' && hasChecksum(gnu.sha256) ? gnu.url : undefined,
  }
}

export function useBetaRelease() {
  const [release, setRelease] = createSignal<ReturnType<typeof betaRelease>>(undefined)
  onSettled(() => {
    if (typeof window === 'undefined') return
    fetch('/beta.json')
      .then(response => response.ok ? response.json() : undefined)
      .then(data => { if (data) setRelease(betaRelease(data)) })
      .catch(() => { /* Keep the server-rendered link to GitHub Releases. */ })
  })
  return release
}
