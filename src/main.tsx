import { LanguageContext, translations } from './i18n'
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

function App() {
  const [tab, go] = useState(0)
  const [{ profiles, groups: rawGroups, installed, admin }, setSnapshot] = useState<Snapshot>(empty)
  const [{ selected, tun, automatic, language }, setPrefs] = useState<Preferences>({
    selected: '',
    tun: false,
    automatic: false,
    language: 'system',
  })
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
  const [checkedAt, checkInfo] = useState<Date | null>()
  const [dialog, open] = useState<Dialog | null>(null)
  const [busy, working] = useState('')
  const [notice, notify] = useState<{ msg: string; error: boolean }>()
  const [failure, fail] = useState('')
  const [pendingTun, askTun] = useState(false)
  const [collapsed, collapse] = useState(false)
  const trying = useRef(false)
  const modal = useRef<HTMLDialogElement>(null)
  const previous = useRef(false)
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
  const locked = !!session || !!busy
  const active = !!session
  const dns = session?.dns
  const dnsIssue = dns === 'timeout' || dns === 'adapter' || dns === 'rejected'
  const outdated =
    latest &&
    installed &&
    (latest.core !== installed.core ||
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
    const live = await invoke<Session | null>('status')
    if (previous.current && !live) toast(t('Процесс Xray завершился'), true)
    previous.current = !!live
    setSession(live)
    if (live) mode(live.tun)
  }
  const check = async () => {
    if (!isTauri()) return
    setChecking(true)
    setAppError('')
    const appCheck = invoke<string | null>('check_app')
      .then(setAppUpdate)
      .catch((e) => setAppError(String(e)))
    try {
      const data = await invoke<Versions>('check')
      setLatest(data)
      checkInfo(new Date())
    } catch {
      checkInfo(null)
    } finally {
      await appCheck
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
    const timer = setInterval(update, 1000)
    return () => clearInterval(timer)
  }, [])
  useEffect(() => {
    if (!loaded) return
    invoke('save_preferences', { settings: { selected, tun, automatic, language } }).catch((e) =>
      toast(String(e), true),
    )
  }, [loaded, selected, tun, automatic, language])
  useEffect(() => {
    if (!automatic) return
    void check()
    const timer = setInterval(check, 6 * 3600 * 1000)
    return () => clearInterval(timer)
  }, [automatic])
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
    if (!loaded || session || busy || dialog || !isTauri()) return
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
  }, [loaded, session, busy, dialog, groups])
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
        settings: { selected: current?.id || selected, tun, automatic, language },
      })
      await invoke('restart_for_tun')
    })
  const updateApp = () =>
    task(t('Загружаем и проверяем Veyl'), async () => {
      await invoke('update_app', { version: appUpdate })
    })
  const power = () => {
    if (active)
      return task(t('Отключение'), async () => {
        previous.current = false
        await invoke('disconnect')
        await poll()
      })
    if (!current) {
      if (!groups.length && !collapsed)
        document.querySelector<HTMLTextAreaElement>('.welcome textarea')?.focus()
      else open({ type: 'import' })
      return
    }
    if (!installed) return open({ type: 'core' })
    if (tun && !admin) return restart()
    return task(connecting, async () => {
      await invoke('connect', { id: current.id, tun })
      await poll()
    })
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
    return task(t('Переподключение'), async () => {
      previous.current = false
      await invoke('disconnect')
      try {
        await invoke('connect', { id: dialog.p.id, tun: dialog.tun })
        choose(dialog.p.id)
        mode(dialog.tun)
      } catch (e) {
        if (session)
          try {
            await invoke('connect', { id: session.id, tun: session.tun })
          } catch {
            throw t('Не удалось переключиться или восстановить прежнее подключение.')
          }
        throw t('Переключение не удалось. Прежнее подключение восстановлено. ') + message(String(e))
      } finally {
        await poll()
      }
      open(null)
    })
  }
  const display = active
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
      <div className={'app' + (dnsIssue ? ' degraded' : active && dns !== 'checking' ? ' live' : '')}>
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
                      disabled={!!busy}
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
                      {busy && [connecting, t('Отключение'), t('Переподключение')].includes(busy) ? (
                        <LoaderCircle className="spin" />
                      ) : (
                        <Power strokeWidth={1.85} />
                      )}
                    </motion.button>
                    <h1 aria-live="polite">
                      {busy && !dialog
                        ? busy + '…'
                        : dns === 'checking'
                          ? t('Проверяем DNS…')
                          : dnsIssue
                            ? dns === 'adapter'
                              ? t('Ошибка адаптера')
                              : dns === 'rejected'
                                ? t('Ошибка DNS')
                                : t('DNS не отвечает')
                            : active
                              ? t('Подключено')
                              : t('Отключено')}
                    </h1>
                    <p>
                      {dnsIssue ? (
                        <button className="dnsWarning" onClick={() => go(3)}>
                          {t('TUN включён · Открыть журнал')}
                          <ChevronRight size={14} />
                        </button>
                      ) : tun && !admin ? (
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
                      <button className="secondary" disabled={checking || !!busy} onClick={check}>
                        <RefreshCw className={checking ? 'spin' : ''} />
                        {t('Проверить')}
                      </button>
                    </div>
                    <p className="note">
                      {busy ||
                        (checking
                          ? t('Проверяем версии…')
                          : checkedAt === null
                            ? t('Не удалось проверить Xray и Geo. Повторите позже.')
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
                          {latest?.ip && (
                            <small>
                              {t('На GitHub · ')}
                              {latest.ip} / {latest.site || '—'}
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
                          <small>{t('При запуске и каждые 6 часов')}</small>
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
                    </div>
                    <h2 className="routingHeading">{t('Маршрутизация')}</h2>
                    <div className="box">
                      <Bypass active={active} busy={!!busy} />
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
    <App />
  </MotionConfig>,
)
