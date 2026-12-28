export type Endpoint = {
  index: number
  canPin: boolean
  address: string
  port: number | null
  protocol: string
  network: string
  security: string
  sni?: string
  flow?: string
  tag?: string
}
export type Profile = {
  id: string
  name: string
  managed: boolean
  kind: string
  group: string
  favorite: boolean
  edited: boolean
  endpoints: Endpoint[]
  balanced: boolean
  rules: number
}
export type Group = {
  id: string
  defaultName?: boolean
  name: string
  source: string | null
  meta: {
    title: string
    total: number | null
    used: number | null
    expire: number | null
    suggested: number | null
  }
  updated: number
  interval: number
}
export type Versions = { core: string; ip: string; site: string }
export type Snapshot = { profiles: Profile[]; groups: Group[]; admin: boolean; installed: Versions | null }
export type Session = {
  id: string
  tun: boolean
  port: number
  seconds: number
  dns?: 'checking' | 'ready' | 'timeout' | 'adapter' | 'rejected' | null
}
export type Locale = 'ru' | 'en'
export type Preferences = {
  selected: string
  tun: boolean
  automatic: boolean
  language: 'system' | Locale
  killSwitch: boolean
  logLevel: 'debug' | 'info' | 'warning' | 'error'
}
export type Dialog =
  | { type: 'import'; group?: Group }
  | { type: 'server'; p: Profile; copy?: boolean }
  | { type: 'group'; group?: Group }
  | { type: 'remove'; item: Profile | Group }
  | { type: 'switch'; p: Profile; tun: boolean }
  | { type: 'reset'; p: Profile }
  | { type: 'core' }
export type Operation =
  | { op: 'pin'; id: string; index: number }
  | { op: 'import'; input: string; group?: string; name: string }
  | { op: 'edit'; id: string; name: string; input?: string; target?: string; copy: boolean }
  | { op: 'group'; id?: string; name: string; url?: string; interval: number }
  | { op: 'refresh' | 'reset' | 'favorite'; id: string }
  | { op: 'remove'; id: string; group: boolean }
export type Measurement = { ms: number | null; online: number; checked: number; reason: string | null }
export type Latencies = Record<string, Measurement | 'loading' | undefined>
export const target = (e?: Endpoint) =>
  e?.address
    ? (e.address.includes(':') ? '[' + e.address + ']' : e.address) + (e.port ? ':' + e.port : '')
    : ''
export const protocol = (p: Profile) => {
  const e = p.endpoints[0]
  if (!e) return p.kind
  return [e.protocol, e.network, e.security].filter(Boolean).join(' / ')
}
export const description = (p: Profile, locale: Locale) => {
  const n = p.endpoints.length
  if (locale === 'en')
    return p.balanced ? 'Load balancing · ' + n + (n === 1 ? ' node' : ' nodes') : protocol(p)
  const word =
    n % 100 >= 11 && n % 100 <= 14
      ? 'узлов'
      : n % 10 === 1
        ? 'узел'
        : n % 10 >= 2 && n % 10 <= 4
          ? 'узла'
          : 'узлов'
  return p.balanced ? 'Балансировка · ' + n + ' ' + word : protocol(p)
}
export const date = (n: number, locale: Locale, time = false) =>
  new Date(n * 1000).toLocaleString(locale, {
    day: '2-digit',
    month: '2-digit',
    year: '2-digit',
    ...(time ? { hour: '2-digit', minute: '2-digit' } : {}),
  })
export function bytes(value: number, locale: Locale) {
  let i = 0
  while (value >= 1024 && i < 4) {
    i++
    value /= 1024
  }
  return (
    value.toLocaleString(locale, { maximumFractionDigits: 1 }) +
    ' ' +
    (locale === 'ru' ? ['Б', 'КБ', 'МБ', 'ГБ', 'ТБ'] : ['B', 'KB', 'MB', 'GB', 'TB'])[i]
  )
}
export const elapsed = (s: number) =>
  [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60].map((n) => String(n).padStart(2, '0')).join(':')
export const testable = (p: Profile) =>
  p.endpoints.some(
    (e) =>
      (p.endpoints.length === 1 || e.canPin) &&
      !!e.address &&
      !!e.port &&
      !['HYSTERIA', 'HYSTERIA2', 'WIREGUARD', 'TUIC'].includes(e.protocol) &&
      !['KCP', 'QUIC', 'HYSTERIA', 'UDP'].includes(e.network),
  )
