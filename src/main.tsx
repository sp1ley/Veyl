import { LanguageContext, translations } from './i18n'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { Tray, useTray } from './Tray'
import { TitleBar } from './TitleBar'
import { Bypass } from './Bypass'
import appIcon from '../src-tauri/icons/64x64.png'
import { version } from '../package.json'
import { FlagName } from './Flag'
import { Journal } from './Journal'
import { useLatency } from './useLatency'
import { useEffect, useMemo, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { motion, MotionConfig } from 'motion/react'
import {
  ArrowDownToLine,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  CloudDownload,
  Database,
  Languages,
  ScrollText,
  LoaderCircle,
  Monitor,
  Network,
  Power,
  RefreshCw,
  ShieldCheck,
  Timer,
  X,
} from 'lucide-react'
import './style.css'
import { Delay, Emblem, Servers } from './Servers'
import { Editor } from './Editor'
import {
  description,
  elapsed,
  testable,
  type Dialog,
  type Operation,
  type Preferences,
  type Locale,
  type Profile,
  type Session,
  type Snapshot,
  type Versions,
} from './model'

const empty: Snapshot = { profiles: [], groups: [], admin: false, installed: null }
const checkInterval = 6 * 60 * 60 * 1000
type UpdateCheck = {
  checkedAt: number
  appUpdate: string | null
  appError: string | null
  versions: Versions
}

function App() {
  const [tab, go] = useState(0)
  const [{ profiles, groups: rawGroups, installed, admin }, setSnapshot] = useState<Snapshot>(empty)
  const [prefs, setPrefs] = useState<Preferences>({
    killSwitch: false,
    logLevel: 'warning',
    selected: '',
    tun: false,
    automatic: false,
    language: 'system',
  })
  const { selected, tun, automatic, language, killSwitch, logLevel } = prefs
  const [system, setSystem] = useState<Locale>(navigator.language.startsWith('ru') ? 'ru' : 'en')
  const locale = language === 'system' ? system : language
  const { t, message } = translations[locale]
  const groups = useMemo(
    () => rawGroups.map((g) => (g.defaultName ? { ...g, name: t('Мои серверы') } : g)),
    [rawGroups, t],
  )
  useEffect(() => {
    document.documentElement.lang = locale
  }, [locale])
  const [loaded, setLoaded] = useState(false)
  const [session, setSession] = useState<Session | null>(null)
  const [latest, setLatest] = useState<Versions>()
  const [appUpdate, setAppUpdate] = useState<string | null>()
  const [appError, setAppError] = useState('')
  const [checking, setChecking] = useState(false)
  const [checkedAt, checkInfo] = useState<Date>()
  const checkRunning = useRef(false)
  const [dialog, open] = useState<Dialog | null>(null)
  const [busy, working] = useState('')
  const [notice, notify] = useState<{ msg: string; error: boolean }>()
  const [failure, fail] = useState('')
  const [pendingTun, askTun] = useState(false)
  const [collapsed, collapse] = useState(false)
  const trying = useRef(false)
  const modal = useRef<HTMLDialogElement>(null)
  const [blocked, block] = useState(false)
  const [heldProxy, holdProxy] = useState(false)
  const incident = useRef(0)
  const pollVersion = useRef(0)
  const toast = (msg: string, error = false) => notify({ msg, error })
  const modes = [
    [t('Системный прокси'), Monitor],
    ['TUN', Network],
  ] as const
  const connecting = locale === 'en' ? 'Connecting' : 'Подключение'
  const current = profiles.find((p) => p.id === (session?.id || selected)) || profiles[0]
  const { ping, recheck, testing, latencies } = useLatency(current, loaded, (msg) => toast(msg, true))
  const checkingCurrent = !!current && latencies[current.id] === 'loading'
  const needsAdmin = loaded && !admin && (tun || pendingTun)
  const locked = !!session || !!busy || blocked
  const active = !!session
  const dns = session?.dns
  const dnsIssue = dns === 'timeout' || dns === 'adapter' || dns === 'rejected'
  const outdated =
    latest &&
    installed &&
    ((latest.core && latest.core !== installed.core) ||
      (!!installed.ip &&
        ((latest.ip && latest.ip !== installed.ip) || (latest.site && latest.site !== installed.site))))
  const choose = (id: string) => setPrefs((p) => ({ ...p, selected: id }))
  const mode = (tun: boolean) => setPrefs((p) => (p.tun === tun ? p : { ...p, tun }))
  const refresh = async () => {
    const s = await invoke<Snapshot>('snapshot')
    setSnapshot(s)
    return s
  }
  const poll = async () => {
    const n = ++pollVersion.current
    const result = await invoke<{session: Session | null; blocked: boolean; heldProxy: boolean; incident: number}>('status')
    if (n !== pollVersion.current) return
    if (incident.current !== result.incident) toast('Потеряно соединение с Xray или адаптером TUN', true)
    incident.current = result.incident
    setSession(result.session)
    block(result.blocked)
    holdProxy(result.heldProxy)
  }
  const check = async (force: boolean) => {
    if (!isTauri() || checkRunning.current) return
    checkRunning.current = true
    setChecking(true)
    setAppError('')
    try {
      const data = await invoke<UpdateCheck>('check', { force })
      setAppUpdate(data.appUpdate)
      setAppError(data.appError ?? '')
      setLatest(data.versions)
      checkInfo(new Date(data.checkedAt * 1000))
    } catch (e) {
      setAppUpdate(undefined)
      setAppError(String(e))
      setLatest(undefined)
      checkInfo(new Date())
    } finally {
      checkRunning.current = false
      setChecking(false)
    }
  }
  useEffect(() => {
    if (!isTauri()) return
    invoke<Preferences & { systemLanguage: Locale }>('preferences')
      .then(({ systemLanguage, ...p }) => {
        setSystem(systemLanguage)
        setPrefs(p)
        setLoaded(true)
      })
      .catch((e) => toast(String(e), true))
    refresh().catch((e) => toast(String(e), true))
    const update = () => poll().catch(() => toast(t('Нет связи с приложением'), true))
    update()
    const off = listen('connection-lost', update)
    const timer = setInterval(update, 1000)
    return () => {
      clearInterval(timer)
      void off.then((stop) => stop())
    }
  }, [])
  useEffect(() => {
    if (!loaded) return
    invoke('save_preferences', { settings: prefs }).catch((e) =>
      toast(String(e), true),
    )
  }, [loaded, prefs])
  useEffect(() => {
    if (!automatic || checking) return
    // A restart must not extend the lifetime of a previous check.
    const delay = checkedAt ? Math.max(0, checkedAt.getTime() + checkInterval - Date.now()) : 0
    const timer = setTimeout(() => void check(false), delay)
    return () => clearTimeout(timer)
  }, [automatic, checking, checkedAt])
  useEffect(() => {
    if (!notice) return
    const timer = setTimeout(() => notify(undefined), 5200)
    return () => clearTimeout(timer)
  }, [notice])
  useEffect(() => {
    fail('')
    if (dialog) modal.current?.showModal()
    else modal.current?.close()
  }, [dialog])
  const task = async (label: string, action: () => Promise<void>) => {
    if (trying.current) return
    trying.current = true
    working(label)
    fail('')
    try {
      if (!isTauri()) throw Error(t('Откройте Veyl в приложении Windows'))
      await action()
    } catch (e) {
      if (dialog) fail(String(e))
      else toast(String(e), true)
    } finally {
      working('')
      trying.current = false
    }
  }

  const run = (request: Operation) =>
    task(
      request.op === 'refresh'
        ? t('Обновляем подписку')
        : request.op === 'import'
          ? t('Импортируем')
          : t('Сохраняем'),
      async () => {
        const r = await invoke<{ id?: string; count?: number; skipped?: number; group?: string }>('manage', {
          request,
        })
        const s = await refresh()
        if (
          !active &&
          r.id &&
          (request.op === 'import' ||
            request.op === 'pin' ||
            (request.op === 'edit' && request.copy) ||
            !s.profiles.some((p) => p.id === current?.id))
        )
          choose(r.id)
        if (request.op === 'import' || request.op === 'pin') go(0)
        if (request.op !== 'favorite') {
          open(null)

          if (r.count)
            toast(t('Загружено профилей — ') + r.count + (r.skipped ? t(' · Пропущено — ') + r.skipped : ''))
          else
            toast(
              request.op === 'pin'
                ? t('Отдельный сервер добавлен в группу')
                : request.op === 'remove'
                  ? t('Удалено')
                  : t('Изменения сохранены'),
            )
        }
      },
    )
  const attempts = useRef(new Map<string, number>())
  useEffect(() => {
    if (!loaded || blocked || session || busy || dialog || !isTauri()) return
    const trigger = () => {
      const now = Date.now() / 1000
      const g = groups.find(
        (g) =>
          g.source &&
          g.interval &&
          now - g.updated >= 3600 * g.interval &&
          now - (attempts.current.get(g.id) || 0) > 900,
      )
      if (g) {
        attempts.current.set(g.id, now)
        void run({ op: 'refresh', id: g.id })
      }
    }
    const first = setTimeout(trigger, 1800)
    const timer = setInterval(trigger, 60000)
    return () => {
      clearTimeout(first)
      clearInterval(timer)
    }
  }, [loaded, blocked, session, busy, dialog, groups])
  const install = async (geo: boolean) =>
    task(geo ? t('Обновляем Geo') : t('Устанавливаем Xray'), async () => {
      await invoke('install', { geo })
      await refresh()
      open(null)
      toast(geo ? t('Базы Geo обновлены') : t('Xray-core готов к работе'))
    })
  const restart = () =>
    task(t('Ожидаем разрешения Windows'), async () => {
      await invoke('save_preferences', {
        settings: { ...prefs, selected: current?.id || selected },
      })
      await invoke('restart_for_tun')
    })
  const updateApp = () =>
    task(t('Загружаем и проверяем Veyl'), async () => {
      await invoke('update_app', { version: appUpdate })
    })
  const power = () => {
    if (active || blocked)
      return task(t('Отключение'), async () => {
        try {
          await invoke('disconnect')
        } finally {
          await poll()
        }
      })
    if (!current) {
      if (!groups.length && !collapsed)
        document.querySelector<HTMLTextAreaElement>('.welcome textarea')?.focus()
      else open({ type: 'import' })
      return
    }
    if (!installed) return open({ type: 'core' })
    if (needsAdmin) return restart()
    return start(current, tun)
  }
  const select = (p: Profile) => {
    if (busy) return
    go(0)
    if (current?.id === p.id) {
      if (testable(p)) recheck(p)
      else open({ type: 'server', p })
      return
    }
    if (active) return open({ type: 'switch', p, tun })
    choose(p.id)
  }
  const confirm = () => {
    if (dialog?.type === 'core') return install(false)
    if (dialog?.type !== 'switch') return
    if (dialog.tun && !admin) {
      open(null)
      askTun(true)
      return
    }
    return start(dialog.p, dialog.tun)
  }
  const start = (profile: Profile, nextTun: boolean) =>
    task(active || blocked ? t('Переподключение') : connecting, async () => {
      try {
        await invoke('connect', { id: profile.id, tun: nextTun, replace: session?.id, settings: prefs })
        choose(profile.id)
        mode(nextTun)
        open(null)
      } catch (e) {
        if (!dialog && document.hidden) void invoke('tray_action', { action: 'open' })
        throw e
      } finally {
        await poll()
      }
    })
  const changing = [connecting, t('Отключение'), t('Переподключение')].includes(busy)
  const statusText = changing ? busy + '…' : blocked ? (heldProxy ? t('Прокси недоступен') : t('Трафик заблокирован'))
    : dns === 'checking' ? t('Проверяем DNS…')
    : dnsIssue ? (dns === 'adapter' ? t('Ошибка адаптера') : dns === 'rejected' ? t('Ошибка DNS') : t('DNS не отвечает'))
    : active ? t('Подключено') : t('Отключено')
  const servers = useMemo(() => profiles.map(({id, name}) => ({id, name})), [profiles])
  useTray({
    locale, active, heldProxy, blocked: blocked && !changing, servers,
    status: statusText, mode: modes[Number(tun)][0],
    phase: changing || dns === 'checking' ? 'busy' : blocked || dnsIssue ? 'error' : active ? 'live' : 'off',
    name: current?.name ?? '', selected: current?.id, disabled: !!busy || !!dialog || !loaded,
  }, (action, id) => {
    if (trying.current || dialog || !loaded) return
    if (action === 'choose') {
      const target = profiles.find((p) => p.id === id)
      if (target && target.id !== current?.id) active ? start(target, tun) : choose(target.id)
    } else if (action === 'reconnect' && current && (active || blocked)) void start(current, tun)
    else if (action === 'disconnect' && (active || blocked)) void power()
    else if (action === 'connect' && !active && !blocked) {
      if (!installed || needsAdmin) void invoke('tray_action', { action: 'open' })
      void power()
    }
  })
  const display = blocked ? (heldProxy ? t('Отключить прокси') : t('Снять блокировку')) : active
    ? t('Отключиться')
    : !current
      ? t('Добавить серверы')
      : !installed
        ? t('Установить Xray-core')
        : needsAdmin
          ? t('Перезапустить от администратора')
          : t('Подключиться')
  return (
    <LanguageContext.Provider value={translations[locale]}>
      <div className={'app' + (blocked || dnsIssue ? ' degraded' : active && dns !== 'checking' ? ' live' : '')}>
        <TitleBar
          tab={tab}
          go={go}
          collapsed={collapsed}
          toggle={() => collapse(!collapsed)}
          outdated={!!outdated || !!appUpdate}
          appUpdate={appUpdate}
          onError={(msg) => toast(msg, true)}
        />
        <main className={'home' + (collapsed ? ' collapsed' : '')}>
          <Servers
            onCollapse={() => collapse(true)}
            {...{ profiles, groups, current, busy, open, select, run, ping, latencies, testing }}
            active={session?.id}
          />
          <div className="connection">
            {tab === 0 && (
              <header>
                <div className="modes" aria-label={t('Режим подключения')}>
                  {modes.map(([name, Icon], i) => (
                    <button
                      key={name}
                      disabled={!!busy || blocked}
                      aria-pressed={tun === !!i}
                      onClick={() => {
                        askTun(!!i && !admin && active)
                        if (tun === !!i || (i === 1 && active && !admin)) return
                        if (active && current) open({ type: 'switch', p: current, tun: !!i })
                        else mode(!!i)
                      }}
                    >
                      {tun === !!i && (
                        <motion.b
                          layoutId="mode"
                          transition={{ type: 'spring', stiffness: 420, damping: 35 }}
                        />
                      )}
                      <Icon size={18} />
                      {name}
                    </button>
                  ))}
                </div>
              </header>
            )}
            {tab === 0 && (
              <div className={'dashboard' + (needsAdmin ? ' needsAdmin' : '')}>
                {needsAdmin && (
                  <div className="elevationBanner" role="status">
                    <ShieldCheck size={21} />
                    <div>
                      <strong>{t('Для TUN нужны права администратора')}</strong>
                      {active && <p>{t('При перезапуске прокси отключится.')}</p>}
                      <button disabled={!!busy} onClick={restart}>
                        {t('Перезапустить от администратора')}
                        <ChevronRight size={15} />
                      </button>
                    </div>
                  </div>
                )}
                <section className="hero">
                  <div className="control">
                    <motion.button
                      aria-label={display}
                      title={display}
                      disabled={!!busy}
                      className="power"
                      onClick={power}
                      whileHover={{ scale: 1.04 }}
                      whileTap={{ scale: 0.96 }}
                    >
                      <span className="lens" />
                      {changing ? (
                        <LoaderCircle className="spin" />
                      ) : (
                        <Power strokeWidth={1.85} />
                      )}
                    </motion.button>
                    <h1 aria-live="polite">
                      {busy && !dialog ? busy + '…' : statusText}
                    </h1>
                    <p>
                      {blocked && !changing ? (
                        <>
                          {heldProxy ? t('Питание отключит прокси') : t('Питание снимет блокировку')} ·{' '}
                          <button className="dnsWarning" disabled={!!busy || !current}
                            onClick={() => current && start(current, tun)}>{t('Переподключиться')}</button>
                        </>
                      ) : dnsIssue ? (
                        <button className="dnsWarning" onClick={() => go(3)}>
                          {t('TUN включён · Открыть журнал')}
                          <ChevronRight size={14} />
                        </button>
                      ) : needsAdmin ? (
                        t('Требуется перезапуск Veyl')
                      ) : session ? (
                        elapsed(session.seconds)
                      ) : current ? (
                        installed ? (
                          t('Нажмите для подключения')
                        ) : (
                          t('Установите Xray-core для подключения')
                        )
                      ) : (
                        t('Добавьте сервер для подключения')
                      )}
                    </p>
                  </div>
                </section>
                {current && (
                  <section className="controls">
                    <button className="select" onClick={() => open({ type: 'server', p: current })}>
                      <Emblem p={current} />
                      <span className="info">
                        <strong>
                          <FlagName name={current.name} compact />
                        </strong>
                        <small>{description(current, locale)}</small>
                      </span>
                      <ChevronRight size={20} />
                    </button>
                    {testable(current) ? (
                      <button
                        className="delayButton"
                        title={t('Проверить TCP-задержку')}
                        disabled={checkingCurrent}
                        onClick={() => recheck(current)}
                      >
                        <Timer size={16} />
                        <span>
                          {checkingCurrent
                            ? t('Проверяем…')
                            : current.balanced
                              ? t('Проверить узлы')
                              : t('Проверить задержку')}
                        </span>
                        {latencies[current.id] !== undefined && (
                          <Delay detailed value={latencies[current.id]} />
                        )}
                      </button>
                    ) : (
                      <p className="hint">{t('TCP-проверка для этого профиля недоступна')}</p>
                    )}
                  </section>
                )}
              </div>
            )}
            {tab !== 0 && (
              <motion.section
                className={tab === 3 ? 'page logPage' : 'page'}
                key={tab}
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ duration: 0.15 }}
              >
                {tab === 3 && <Journal />}
                {tab === 1 && (
                  <>
                    <div className="heading">
                      <h1>{t('Обновления')}</h1>
                      <button className="secondary" disabled={checking || !!busy} onClick={() => void check(true)}>
                        <RefreshCw className={checking ? 'spin' : ''} />
                        {t('Проверить')}
                      </button>
                    </div>
                    <p className="note">
                      {busy ||
                        (checking
                          ? t('Проверяем версии…')
                          : checkedAt && !latest?.core
                            ? t('Не удалось проверить Xray. Повторите позже.')
                            : checkedAt
                              ? t('Проверено в ') +
                                checkedAt.toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' }) +
                                (!latest?.ip || !latest?.site ? t(' · Geo недоступны') : '')
                              : t('Проверка обновлений вручную'))}
                    </p>
                    <div className="box">
                      <div className="row appUpdate">
                        <img src={appIcon} width={30} height={30} alt="" />
                        <div className="info">
                          <strong>Veyl {version}</strong>
                          <small>
                            {appUpdate
                              ? t('Доступна версия ') +
                                appUpdate +
                                (active
                                  ? t(' · Сначала отключитесь')
                                  : t(' · Профили и настройки сохранятся'))
                              : appUpdate === null && !appError
                                ? t('Новых версий нет')
                                : 'GitHub Releases'}
                          </small>
                          {appError && <small className="failure">{message(appError)}</small>}
                        </div>
                        {appUpdate && (
                          <button className="primary" disabled={locked || checking} onClick={updateApp}>
                            <ArrowDownToLine /> {t('Обновить и перезапустить')}
                          </button>
                        )}
                      </div>
                      <div className="row">
                        <span className="tile">
                          <CloudDownload />
                        </span>
                        <div className="info">
                          <strong>Xray-core</strong>
                          <small>
                            {installed?.core || t('Не установлен')}
                            {latest?.core &&
                              ' · ' +
                                (latest.core === installed?.core
                                  ? t('Актуальная версия')
                                  : t('Доступна ') + latest.core)}
                          </small>
                        </div>
                        <button className="primary" disabled={locked} onClick={() => install(false)}>
                          <ArrowDownToLine />
                          {!installed
                            ? t('Установить')
                            : latest?.core === installed.core
                              ? t('Переустановить')
                              : t('Обновить')}
                        </button>
                      </div>
                      <div className="row">
                        <span className="tile">
                          <Database />
                        </span>
                        <div className="info">
                          <strong>{t('GeoIP и GeoSite')}</strong>
                          <small>
                            {!installed
                              ? t('Входят в комплект Xray')
                              : !installed.ip
                                ? t('Из комплекта Xray')
                                : 'V2Fly · ' + installed.ip + ' / ' + installed.site}
                          </small>
                          {(latest?.ip || latest?.site) && (
                            <small>
                              {t('На GitHub · ')}
                              {latest.ip || '—'} / {latest.site || '—'}
                            </small>
                          )}
                        </div>
                        <button
                          className="secondary"
                          disabled={locked || !installed}
                          onClick={() => install(true)}
                        >
                          <RefreshCw />
                          {t('Обновить Geo')}
                        </button>
                      </div>
                    </div>
                    <p className="note">
                      {active
                        ? t('Отключитесь перед обновлением.')
                        : t(
                            'Ядро загружается из XTLS/Xray-core. Отдельное обновление Geo заменит обе базы версиями V2Fly. Файлы проверяются по SHA-256.',
                          )}
                    </p>
                  </>
                )}
                {tab === 2 && (
                  <>
                    <div className="heading">
                      <h1>{t('Настройки')}</h1>
                    </div>

                    <div className="box">
                      <label className="row" htmlFor="language">
                        <Languages />
                        <div className="info">
                          <strong>{t('Язык интерфейса')}</strong>
                        </div>
                        <select
                          id="language"
                          disabled={!loaded || !!busy}
                          value={language}
                          onChange={(e) => {
                            const choice = e.currentTarget.value as Preferences['language']
                            setPrefs((p) => ({ ...p, language: choice }))
                          }}
                        >
                          <option value="system">{t('Как в Windows')}</option>
                          <option value="ru" lang="ru">
                            Русский
                          </option>
                          <option value="en" lang="en">
                            English
                          </option>
                        </select>
                      </label>
                      <div className="row">
                        <CloudDownload />
                        <div className="info">
                          <strong>{t('Проверять обновления')}</strong>
                          <small>{t('Раз в 6 часов, в том числе после перезапуска')}</small>
                        </div>
                        <button
                          role="switch"
                          aria-label={t('Проверять обновления')}
                          aria-checked={automatic}
                          disabled={!loaded}
                          onClick={() => setPrefs((p) => ({ ...p, automatic: !p.automatic }))}
                        >
                          <span />
                        </button>
                      </div>
                      <label className="row" htmlFor="logLevel">
                        <ScrollText />
                        <div className="info">
                          <strong>{t('Уровень журнала Xray')}</strong>
                          <small>{t('Изменения вступят в силу при переподключении')}</small>
                        </div>
                        <select id="logLevel" disabled={!loaded || !!busy} value={logLevel}
                          onChange={(e) => {
                            const level = e.currentTarget.value as Preferences['logLevel']
                            setPrefs((p) => ({...p, logLevel: level}))
                          }}>
                          {['Debug', 'Info', 'Warning', 'Error'].map(level =>
                            <option key={level} value={level.toLowerCase()}>{level}</option>)}
                        </select>
                      </label>
                    </div>
                    <h2 className="routingHeading">{t('Маршрутизация')}</h2>
                    <div className="box">
                      <div className="row">
                        <ShieldCheck />
                        <div className="info">
                          <strong>Kill Switch</strong>
                          <small>{tun
                            ? t('TUN блокирует трафик вне Xray при обрыве связи. Нужны права администратора.')
                            : t('При сбое оставить прокси включённым. Защищает только приложения, использующие прокси Windows.')}
                            {locked && ' · ' + t('Для изменения отключитесь')}</small>
                        </div>
                        <button role="switch" aria-label="Kill Switch" aria-checked={killSwitch}
                          disabled={locked || !loaded} onClick={() => setPrefs((p) => ({...p, killSwitch: !p.killSwitch}))}>
                          <span />
                        </button>
                      </div>
                      <Bypass active={active} busy={!!busy} tun={tun} />
                    </div>
                  </>
                )}
              </motion.section>
            )}
          </div>
        </main>
        <dialog
          ref={modal}
          onCancel={(e) => {
            e.preventDefault()
            if (!busy) open(null)
          }}
          onClick={(e) => {
            if (e.target === modal.current && !busy) open(null)
          }}
        >
          {dialog && (
            <Editor
              key={dialog.type + (dialog.type === 'server' ? String(dialog.copy) : '')}
              {...{ dialog, open, busy, groups, run, confirm }}
              active={dialog.type === 'group' && session ? current?.group : session?.id}
              error={message(failure)}
            />
          )}
        </dialog>
        {notice && (
          <button className="toast" role="status" onClick={() => notify(undefined)}>
            {notice.error ? <CircleAlert color="#ffa9af" /> : <CircleCheck color="#8ce5c5" />}
            {message(notice.msg)}
            <X size={15} />
          </button>
        )}
      </div>
    </LanguageContext.Provider>
  )
}
createRoot(document.getElementById('root')!).render(
  <MotionConfig reducedMotion="user">
    {isTauri() && getCurrentWindow().label === 'tray' ? <Tray /> : <App />}
  </MotionConfig>,
)
