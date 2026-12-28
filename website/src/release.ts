import { createSignal, onSettled } from 'solid-js'
import { REPO_URL } from './i18n.ts'

export type ReleaseChannel = 'stable' | 'beta'

export const releases = REPO_URL + '/releases'
const mac = 'aarch64-apple-darwin'
const linux = 'x86_64-unknown-linux-gnu'
const windows = 'x86_64-pc-windows-msvc'

const VERSION_PATTERN: Record<ReleaseChannel, RegExp> = {
  stable: /^\d+\.\d+\.\d+$/,
  beta: /^\d+\.\d+\.\d+-beta\.\d+(?:\.\d+)?$/,
}

export interface ManifestTarget {
  url?: string
  sha256?: string
  signed?: boolean
  notarized?: boolean
  size?: number
}

export interface Manifest {
  schema_version?: number
  product?: string
  channel?: string
  version?: string
  targets?: Record<string, ManifestTarget>
}

export interface ReleaseInfo {
  channel: ReleaseChannel
  version: string
  notes: string
  mac?: string
  linux?: string
  windows?: string
}

export function parseRelease(data: Manifest, expectedChannel: ReleaseChannel): ReleaseInfo | undefined {
  if (!data || typeof data !== 'object') return
  const version = data.version
  if (
    data.schema_version !== 1 ||
    data.product !== 'cadio' ||
    data.channel !== expectedChannel ||
    typeof version !== 'string' ||
    !VERSION_PATTERN[expectedChannel].test(version)
  ) {
    return
  }
  const base = releases + '/download/v' + version + '/cadio-' + version + '-'
  const apple = data.targets?.[mac]
  const gnu = data.targets?.[linux]
  const msvc = data.targets?.[windows]
  const hasChecksum = (value: unknown) => typeof value === 'string' && /^[a-f0-9]{64}$/.test(value)
  return {
    channel: expectedChannel,
    version,
    notes: releases + '/tag/v' + version,
    mac:
      apple?.signed === true &&
      apple.notarized === true &&
      hasChecksum(apple.sha256) &&
      apple.url === base + mac + '.zip'
        ? apple.url
        : undefined,
    linux: gnu?.url === base + linux + '.tar.gz' && hasChecksum(gnu.sha256) ? gnu.url : undefined,
    windows: msvc?.url === base + windows + '.zip' && hasChecksum(msvc.sha256) ? msvc.url : undefined,
  }
}

export function stableRelease(data: Manifest): ReleaseInfo | undefined {
  return parseRelease(data, 'stable')
}

export function betaRelease(data: Manifest): ReleaseInfo | undefined {
  return parseRelease(data, 'beta')
}

export function useReleases() {
  const [feeds, setFeeds] = createSignal<Partial<Record<ReleaseChannel, ReleaseInfo>>>({})
  onSettled(() => {
    if (typeof window === 'undefined') return
    const endpoints: Array<[ReleaseChannel, string]> = [
      ['stable', '/latest.json'],
      ['beta', '/beta.json'],
    ]
    for (const [channel, path] of endpoints) {
      fetch(path)
        .then(response => (response.ok ? response.json() : undefined))
        .then(data => {
          const parsed = data ? parseRelease(data, channel) : undefined
          if (parsed) setFeeds(prev => ({ ...prev, [channel]: parsed }))
        })
        .catch(() => { /* Keep the server-rendered link to GitHub Releases. */ })
    }
  })
  return feeds
}
