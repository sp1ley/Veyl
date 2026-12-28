import { useEffect, useRef, useState } from 'react'
import { Check, CircleAlert, CircleCheck, Info, TriangleAlert, Trash2, Copy } from 'lucide-react'
import { invoke, isTauri } from '@tauri-apps/api/core'

const icons = { info: Info, ok: CircleCheck, warn: TriangleAlert, error: CircleAlert }
const levels = { info: 'Информация', ok: 'Успешно', warn: 'Предупреждение', error: 'Ошибка' }
type Entry = { time: number; source: string; level: keyof typeof icons; message: string; count: number }
const stamp = (time: number) => new Date(time).toLocaleTimeString('ru-RU', { hour12: false })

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
        if (v === version.current) show(rows)
      } catch {
        fail('Не удалось прочитать журнал')
      }
    }
    void read()
    const timer = auto ? setInterval(read, 900) : undefined
    return () => {
      ++version.current
      clearInterval(timer)
    }
  }, [auto, traffic])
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
      fail('Не удалось очистить журнал')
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
      fail('Выделите нужные строки и нажмите Ctrl+C')
    }
  }
  return (
    <div className="journal">
      <div className="heading">
        <h1>Журнал</h1>
        <button
          className="icon"
          title="Скопировать видимые записи"
          disabled={!visible.length}
          onClick={copy}
        >
          {copied ? <Check /> : <Copy />}
        </button>
        <button className="icon" title="Очистить раздел" disabled={!entries.length} onClick={clear}>
          <Trash2 />
        </button>
      </div>
      <div className="seg">
        {['События', 'Соединения', 'Проблемы'].map((name, i) => (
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
          aria-label="Фильтр журнала"
          placeholder={
            traffic ? 'Фильтр по адресу, порту или маршруту' : 'Фильтр по сообщению или источнику'
          }
          value={query}
          onChange={(e) => search(e.target.value)}
        />
        <div>
          <Switch label="Автообновление" on={auto} toggle={() => refresh(!auto)} />
          <Switch label="Автопрокрутка" on={follow} toggle={() => scroll(!follow)} />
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
              ? 'Совпадений нет'
              : filter === 2
                ? 'Предупреждений и ошибок нет'
                : traffic
                  ? 'После подключения здесь появятся запросы Xray'
                  : 'Пока нет событий'}
          </p>
        )}
      </div>
      <p className="note">
        {error ||
          (traffic
            ? 'До 300 записей в памяти. При копировании видны адреса сайтов.'
            : 'Последние 300 событий. Журнал очищается при выходе.')}
      </p>
    </div>
  )
}
