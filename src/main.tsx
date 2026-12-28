import { TitleBar } from './TitleBar'
import { FlagName } from './Flag'
import { Journal } from './Journal'
import { useLatency } from './useLatency'
import { useEffect, useRef, useState } from 'react'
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
  type Profile,
  type Session,
  type Snapshot,
  type Versions,
} from './model'

const modes = [
  ['Системный прокси', Monitor],
  ['TUN', Network],
] as const
const empty: Snapshot = { profiles: [], groups: [], admin: false, installed: null }

function App() {
  const [tab, go] = useState(0)
  const [{ profiles, groups, installed, admin }, setSnapshot] = useState<Snapshot>(empty)
  const [{ selected, tun, automatic }, setPrefs] = useState<Preferences>({
    selected: '',
    tun: false,
    automatic: false,
  })
  const [loaded, setLoaded] = useState(false)
  const [session, setSession] = useState<Session | null>(null)
  const [latest, setLatest] = useState<Versions>()
  const [checking, setChecking] = useState(false)
  const [checkMessage, checkInfo] = useState('')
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
    if (previous.current && !live) toast('Процесс Xray завершился', true)
    previous.current = !!live
    setSession(live)
    if (live) mode(live.tun)
  }
  const check = async () => {
    if (!isTauri()) return
    setChecking(true)
    try {
      const data = await invoke<Versions>('check')
      setLatest(data)
      checkInfo(
        'Проверено в ' +
          new Date().toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' }) +
          (!data.ip || !data.site ? ' · Geo недоступны' : ''),
      )
    } catch {
      checkInfo('Нет доступа к GitHub. Повторите позже.')
    } finally {
      setChecking(false)
    }
  }
  useEffect(() => {
    if (!isTauri()) return
    invoke<Preferences>('preferences')
      .then((p) => {
        setPrefs(p)
        setLoaded(true)
      })
      .catch((e) => toast(String(e), true))
    refresh().catch((e) => toast(String(e), true))
    const update = () => poll().catch(() => toast('Нет связи с приложением', true))
    update()
    const timer = setInterval(update, 1000)
    return () => clearInterval(timer)
  }, [])
  useEffect(() => {
    if (!loaded) return
    invoke('save_preferences', { settings: { selected, tun, automatic } }).catch((e) =>
      toast(String(e), true),
    )
  }, [loaded, selected, tun, automatic])
  useEffect(() => {
    if (!automatic) return
    void check()
    const timer = setInterval(check, 6 * 3600 * 1000)
    return () => clearInterval(timer)
  }, [automatic])
  useEffect(() => {
    if (!notice) return
    const t = setTimeout(() => notify(undefined), 5200)
    return () => clearTimeout(t)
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
      if (!isTauri()) throw Error('Откройте PonyX в приложении Windows')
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
        ? 'Обновляем подписку'
        : request.op === 'import'
          ? 'Импортируем'
          : 'Сохраняем',
      async () => {
        const r = await invoke<{ id?: string; count?: number; skipped?: number; group?: string }>(
          'manage',
          { request },
        )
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
            toast('Загружено профилей — ' + r.count + (r.skipped ? ' · Пропущено — ' + r.skipped : ''))
          else
            toast(
              request.op === 'pin'
                ? 'Отдельный сервер добавлен в группу'
                : request.op === 'remove'
                  ? 'Удалено'
                  : 'Изменения сохранены',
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
    task(geo ? 'Обновляем Geo' : 'Устанавливаем Xray', async () => {
      await invoke('install', { geo })
      await refresh()
      open(null)
      toast(geo ? 'Базы Geo обновлены' : 'Xray-core готов к работе')
    })
  const restart = () =>
    task('Ожидаем разрешения Windows', async () => {
      await invoke('save_preferences', { settings: { selected: current?.id || selected, tun, automatic } })
      await invoke('restart_for_tun')
    })
  const power = () => {
    if (active)
      return task('Отключение', async () => {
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
    return task('Подключение', async () => {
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
    return task('Переподключение', async () => {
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
            throw 'Не удалось переключиться или восстановить прежнее подключение.'
          }
        throw 'Переключение не удалось. Прежнее подключение восстановлено. ' + e
      } finally {
        await poll()
      }
      open(null)
    })
  }
  const display = active
    ? 'Отключиться'
    : !current
      ? 'Добавить серверы'
      : !installed
        ? 'Установить Xray-core'
        : needsAdmin
          ? 'Перезапустить от администратора'
          : 'Подключиться'
  return (
    <div className={'app' + (dnsIssue ? ' degraded' : active && dns !== 'checking' ? ' live' : '')}>
      <TitleBar
        tab={tab}
        go={go}
        collapsed={collapsed}
        toggle={() => collapse(!collapsed)}
        outdated={!!outdated}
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
              <div className="modes" aria-label="Режим подключения">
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
                    <strong>Для TUN нужны права администратора</strong>
                    {active && <p>При перезапуске прокси отключится.</p>}
                    <button disabled={!!busy} onClick={restart}>
                      Перезапустить от администратора <ChevronRight size={15} />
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
                    {busy && ['Подключение', 'Отключение', 'Переподключение'].includes(busy) ? (
                      <LoaderCircle className="spin" />
                    ) : (
                      <Power strokeWidth={1.85} />
                    )}
                  </motion.button>
                  <h1 aria-live="polite">
                    {busy && !dialog
                      ? busy + '…'
                      : dns === 'checking'
                        ? 'Проверяем DNS…'
                        : dnsIssue
                          ? dns === 'adapter'
                            ? 'Ошибка адаптера'
                            : dns === 'rejected'
                              ? 'Ошибка DNS'
                              : 'DNS не отвечает'
                          : active
                            ? 'Подключено'
                            : 'Отключено'}
                  </h1>
                  <p>
                    {dnsIssue ? (
                      <button className="dnsWarning" onClick={() => go(3)}>
                        TUN включён · Открыть журнал <ChevronRight size={14} />
                      </button>
                    ) : tun && !admin ? (
                      'Требуется перезапуск PonyX'
                    ) : session ? (
                      elapsed(session.seconds)
                    ) : current ? (
                      installed ? (
                        'Нажмите для подключения'
                      ) : (
                        'Установите Xray-core для подключения'
                      )
                    ) : (
                      'Добавьте сервер для подключения'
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
                      <small>{description(current)}</small>
                    </span>
                    <ChevronRight size={20} />
                  </button>
                  {testable(current) ? (
                    <button
                      className="delayButton"
                      title="Проверить TCP-задержку"
                      disabled={checkingCurrent}
                      onClick={() => recheck(current)}
                    >
                      <Timer size={16} />
                      <span>
                        {checkingCurrent
                          ? 'Проверяем…'
                          : current.balanced
                            ? 'Проверить узлы'
                            : 'Проверить задержку'}
                      </span>
                      {latencies[current.id] !== undefined && (
                        <Delay detailed value={latencies[current.id]} />
                      )}
                    </button>
                  ) : (
                    <p className="hint">TCP-проверка для этого профиля недоступна</p>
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
                    <h1>Обновления</h1>
                    <button className="secondary" disabled={checking || !!busy} onClick={check}>
                      <RefreshCw className={checking ? 'spin' : ''} />
                      Проверить
                    </button>
                  </div>
                  <p className="note">
                    {busy ||
                      (checking ? 'Проверяем версии…' : checkMessage || 'Проверка обновлений вручную')}
                  </p>
                  <div className="box">
                    <div className="row">
                      <span className="tile">
                        <CloudDownload />
                      </span>
                      <div className="info">
                        <strong>Xray-core</strong>
                        <small>
                          {installed?.core || 'Не установлен'}
                          {latest?.core &&
                            ' · ' +
                              (latest.core === installed?.core
                                ? 'Актуальная версия'
                                : 'Доступна ' + latest.core)}
                        </small>
                      </div>
                      <button className="primary" disabled={locked} onClick={() => install(false)}>
                        <ArrowDownToLine />
                        {!installed
                          ? 'Установить'
                          : latest?.core === installed.core
                            ? 'Переустановить'
                            : 'Обновить'}
                      </button>
                    </div>
                    <div className="row">
                      <span className="tile">
                        <Database />
                      </span>
                      <div className="info">
                        <strong>GeoIP и GeoSite</strong>
                        <small>
                          {!installed
                            ? 'Входят в комплект Xray'
                            : !installed.ip
                              ? 'Из комплекта Xray'
                              : 'V2Fly · ' + installed.ip + ' / ' + installed.site}
                        </small>
                        {latest?.ip && (
                          <small>
                            На GitHub · {latest.ip} / {latest.site || '—'}
                          </small>
                        )}
                      </div>
                      <button
                        className="secondary"
                        disabled={locked || !installed}
                        onClick={() => install(true)}
                      >
                        <RefreshCw />
                        Обновить Geo
                      </button>
                    </div>
                  </div>
                  <p className="note">
                    {active
                      ? 'Отключитесь перед обновлением.'
                      : 'Ядро загружается из XTLS/Xray-core. Отдельное обновление Geo заменит обе базы версиями V2Fly. Файлы проверяются по SHA-256.'}
                  </p>
                </>
              )}
              {tab === 2 && (
                <>
                  <div className="heading">
                    <h1>Настройки</h1>
                  </div>
                  <div className="box">
                    <div className="row">
                      <CloudDownload />
                      <div className="info">
                        <strong>Проверять обновления</strong>
                        <small>Проверять GitHub при запуске и каждые 6 часов. Установка вручную.</small>
                      </div>
                      <button
                        role="switch"
                        aria-label="Проверять обновления"
                        aria-checked={automatic}
                        onClick={() => setPrefs((p) => ({ ...p, automatic: !p.automatic }))}
                      >
                        <span />
                      </button>
                    </div>
                    <div className="row">
                      <Network />
                      <div className="info">
                        <strong>Режим TUN</strong>
                        <small>
                          {admin
                            ? 'Есть права администратора'
                            : 'Выберите TUN для перезапуска от администратора'}
                          . Использует Wintun и DNS Cloudflare. Правила из JSON могут направлять трафик
                          напрямую.
                        </small>
                      </div>
                    </div>
                    <div className="row">
                      <ShieldCheck />
                      <div className="info">
                        <strong>Портативная версия</strong>
                        <small>
                          Файлы хранятся в папке data рядом с PonyX.exe. Профили защищены для текущей
                          учётной записи Windows.
                        </small>
                      </div>
                    </div>
                  </div>
                  <p className="note">PonyX 0.4.1 · Windows x64</p>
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
            error={failure}
          />
        )}
      </dialog>
      {notice && (
        <button className="toast" role="status" onClick={() => notify(undefined)}>
          {notice.error ? <CircleAlert color="#ffa9af" /> : <CircleCheck color="#8ce5c5" />}
          {notice.msg}
          <X size={15} />
        </button>
      )}
    </div>
  )
}
createRoot(document.getElementById('root')!).render(
  <MotionConfig reducedMotion="user">
    <App />
  </MotionConfig>,
)
