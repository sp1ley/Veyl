import { useI18n } from './i18n'
import { useEffect, useRef, useState } from 'react'
import { Check, CircleAlert, CircleCheck, Info, TriangleAlert, Trash2, Copy } from 'lucide-react'
import { invoke, isTauri } from '@tauri-apps/api/core'

const icons = { info: Info, ok: CircleCheck, warn: TriangleAlert, error: CircleAlert }
type Entry = { time: number; source: string; level: keyof typeof icons; message: string; count: number }

function Switch({ label, on, toggle }: { label: string; on: boolean; toggle: () => void }) {
  return (
    <label className="logToggle">
      {label}
      <button role="switch" aria-label={label} aria-checked={on} onClick={toggle}>
        <span />
      </button>
    </label>
  )
}
export function Journal() {
  const { t, locale, message } = useI18n()
  const levels = { info: t('Информация'), ok: t('Успешно'), warn: t('Предупреждение'), error: t('Ошибка') }
  const stamp = (time: number) => new Date(time).toLocaleTimeString(locale, { hour12: false })
  const [entries, show] = useState<Entry[]>([])
  const [filter, pick] = useState(0)
  const [query, search] = useState('')
  const [auto, refresh] = useState(true)
  const [follow, scroll] = useState(true)
  const [copied, mark] = useState(false)
  const [error, fail] = useState('')
  const version = useRef(0)
  const box = useRef<HTMLDivElement>(null)
  const traffic = filter === 1
  useEffect(() => {
    if (!isTauri()) return
    const read = async () => {
      const v = ++version.current
      try {
        const rows = await invoke<Entry[]>('read_events', { traffic })
        if (v === version.current)
          show(
            traffic
              ? rows
              : rows.map((e) => ({ ...e, source: message(e.source), message: message(e.message) })),
          )
      } catch {
        fail(t('Не удалось прочитать журнал'))
      }
    }
    void read()
    const timer = auto ? setInterval(read, 900) : undefined
    return () => {
      ++version.current
      clearInterval(timer)
    }
  }, [auto, traffic, message])
  const needle = query.toLowerCase().trim()
  const visible = entries.filter(
    (e) =>
      (filter !== 2 || e.level === 'warn' || e.level === 'error') &&
      (!needle ||
        [e.source, e.message, levels[e.level], stamp(e.time)].join(' ').toLowerCase().includes(needle)),
  )
  const last = visible.at(-1)
  useEffect(() => {
    if (follow && box.current) box.current.scrollTop = box.current.scrollHeight
  }, [last?.time, last?.count, follow, query, filter, visible.length])
  const clear = async () => {
    try {
      await invoke('clear_events', { traffic })
      ++version.current
      show([])
      fail('')
    } catch {
      fail(t('Не удалось очистить журнал'))
    }
  }
  const clock = (e: Entry) => stamp(e.time) + (traffic ? '.' + String(e.time % 1000).padStart(3, '0') : '')
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(
        visible
          .map((e) =>
            traffic
              ? clock(e) + ' ' + e.message
              : [clock(e), levels[e.level], e.source, e.message, e.count > 1 ? '×' + e.count : '']
                  .join(' ')
                  .trim(),
          )
          .join('\n'),
      )
      fail('')
      mark(true)
      setTimeout(() => mark(false), 1700)
    } catch {
      fail(t('Выделите нужные строки и нажмите Ctrl+C'))
    }
  }
  return (
    <div className="journal">
      <div className="heading">
        <h1>{t('Журнал')}</h1>
        <button
          className="icon"
          title={t('Скопировать видимые записи')}
          disabled={!visible.length}
          onClick={copy}
        >
          {copied ? <Check /> : <Copy />}
        </button>
        <button className="icon" title={t('Очистить раздел')} disabled={!entries.length} onClick={clear}>
          <Trash2 />
        </button>
      </div>
      <div className="seg">
        {[t('События'), t('Соединения'), t('Проблемы')].map((name, i) => (
          <button
            key={i}
            aria-pressed={i === filter}
            onClick={() => {
              if ((i === 1) !== traffic) {
                ++version.current
                show([])
              }
              fail('')
              search('')
              pick(i)
            }}
          >
            {name}
          </button>
        ))}
      </div>
      <div className="logTools">
        <input
          type="search"
          className="search"
          aria-label={t('Фильтр журнала')}
          placeholder={
            traffic ? t('Фильтр по адресу, порту или маршруту') : t('Фильтр по сообщению или источнику')
          }
          value={query}
          onChange={(e) => search(e.target.value)}
        />
        <div>
          <Switch label={t('Автообновление')} on={auto} toggle={() => refresh(!auto)} />
          <Switch label={t('Автопрокрутка')} on={follow} toggle={() => scroll(!follow)} />
        </div>
      </div>
      <div ref={box} className={'entries' + (traffic ? ' traffic' : '')}>
        {visible.map((e, i) => {
          const Icon = icons[e.level]
          return traffic ? (
            <div className="logLine" key={e.time + '-' + i}>
              <time>{clock(e)}</time> {e.message}
            </div>
          ) : (
            <div className={'entry ' + e.level} key={e.time + '-' + i}>
              <Icon size={17} aria-label={levels[e.level]} />
              <div>
                <strong>{e.source}</strong>
                {e.count > 1 && <small> ×{e.count}</small>}
                <p>{e.message}</p>
              </div>
              <time>{clock(e)}</time>
            </div>
          )
        })}
        {!visible.length && (
          <p className="note">
            {needle
              ? t('Совпадений нет')
              : filter === 2
                ? t('Предупреждений и ошибок нет')
                : traffic
                  ? t('После подключения здесь появятся запросы Xray')
                  : t('Пока нет событий')}
          </p>
        )}
      </div>
      <p className="note">
        {error ||
          (traffic
            ? t('До 300 записей в памяти. При копировании видны адреса сайтов.')
            : t('Последние 300 событий. Журнал очищается при выходе.'))}
      </p>
    </div>
  )
}
