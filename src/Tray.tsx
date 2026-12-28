import { useEffect, useEffectEvent, useState } from 'react'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import {
  AppWindow, Check, ChevronLeft, ChevronRight, CircleAlert, CircleCheck,
  CircleDashed, Globe, LogOut, Power, RefreshCw,
} from 'lucide-react'
import { version } from '../package.json'
import type { Locale, Profile } from './model'
import { translations } from './i18n'
import './tray.css'

type Action = 'connect' | 'disconnect' | 'reconnect' | 'choose'
type View = {
  locale: Locale
  phase: 'busy' | 'live' | 'off' | 'error'
  status: string
  mode: string
  name: string
  selected?: string
  active: boolean
  heldProxy: boolean
  blocked: boolean
  disabled: boolean
  servers: Pick<Profile, 'id' | 'name'>[]
}

export function useTray(view: View, execute: (action: Action, id?: string) => void) {
  const run = useEffectEvent(execute)
  useEffect(() => {
    if (!isTauri()) return
    const off = listen<[Action, string]>('tray-action', ({ payload }) => run(...payload))
    return () => { void off.then((stop) => stop()) }
  }, [])
  const { phase, locale, status, mode, name, selected, active, heldProxy, blocked, disabled, servers } = view
  useEffect(() => {
    if (isTauri()) void invoke('sync_tray', { view }).catch(console.error)
  }, [phase, locale, status, mode, name, selected, active, heldProxy, blocked, disabled, servers])
}

const send = (action: Action | 'hide' | 'open' | 'quit', id?: string) =>
  invoke('tray_action', { action, id })

export function Tray() {
  const [view, update] = useState<View>()
  const [picking, pick] = useState(false)
  const [query, search] = useState('')
  const reset = () => { pick(false); search('') }
  useEffect(() => {
    let received = false
    const off = listen<View>('tray-view', ({ payload }) => {
      received = true
      update(payload)
    })
    const clear = listen('tray-reset', reset)
    const hide = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      if (document.querySelector('.trayServers')) reset()
      else void send('hide')
    }
    window.addEventListener('keydown', hide)
    void off.then(() => invoke<View>('tray_view')).then((v) => {
      if (!received && v) update(v)
    })
    return () => {
      window.removeEventListener('keydown', hide)
      for (const p of [off, clear]) void p.then((stop) => stop())
    }
  }, [])
  const { t } = translations[view?.locale ?? 'en']
  const Indicator = view?.phase === 'live' ? CircleCheck : view?.phase === 'error' ? CircleAlert : CircleDashed
  const needle = query.trim().toLowerCase()
  const servers = view?.servers.filter((s) => !needle || s.name.toLowerCase().includes(needle)) ?? []
  return (
    <div className="trayMenu" lang={view?.locale} data-phase={view?.phase}>
      {picking ? (
        <>
          <button onClick={reset}><ChevronLeft />{t('Выбрать сервер')}</button>
          <input autoFocus type="search" aria-label={t('Поиск серверов')} placeholder={t('Поиск серверов')}
            value={query} onChange={(e) => search(e.target.value)} />
          <div className="trayServers">
            {servers.map((s) => (
              <button key={s.id} disabled={view?.disabled} aria-pressed={view?.selected === s.id}
                title={s.name} onClick={() => send('choose', s.id)}>
                <Check /><span>{s.name}</span>
              </button>
            ))}
            {!servers.length && <small>{t('Совпадений нет')}</small>}
          </div>
        </>
      ) : (
        <>
          <div className="trayTitle"><Indicator /><strong>Veyl</strong><small>{version}</small></div>
          {view && <p>{view.status} · {view.mode}</p>}
          <hr />
          <button disabled={!view || view.disabled || (!view.selected && !view.blocked)}
            onClick={() => send(view?.active || view?.blocked ? 'disconnect' : 'connect')}>
            <Power />{view?.blocked ? (view.heldProxy ? t('Отключить прокси') : t('Снять блокировку')) : view?.active ? t('Отключиться') : t('Подключиться')}
          </button>
          <button disabled={view?.disabled || (!view?.active && !view?.blocked)}
            onClick={() => send('reconnect')}><RefreshCw />{t('Переподключиться')}</button>
          <button disabled={view?.disabled || !view?.servers.length} onClick={() => pick(true)}>
            <Globe />{t('Выбрать сервер')}<small title={view?.name}>{view?.name}</small><ChevronRight />
          </button>
          <hr />
          <button onClick={() => send('open')}><AppWindow />{t('Открыть Veyl')}</button>
          <button onClick={() => send('quit')}><LogOut />{t('Выход')}</button>
        </>
      )}
    </div>
  )
}
