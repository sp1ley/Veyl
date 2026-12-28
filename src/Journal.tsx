import { useI18n } from './i18n'
import { memo, useEffect, useRef, useState } from 'react'
import { Check, CircleAlert, CircleCheck, Info, TriangleAlert, Trash2, Copy, Bug, Download } from 'lucide-react'
import { invoke, isTauri } from '@tauri-apps/api/core'

const icons = { debug: Bug, info: Info, ok: CircleCheck, warn: TriangleAlert, error: CircleAlert }
type Entry = { raw: boolean; summary: string; time: number; source: string; level: keyof typeof icons; message: string; count: number }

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
export const Journal = memo(function Journal() {
  const { t, locale, message } = useI18n()
  const levels = { debug: 'Debug', info: t('Информация'), ok: t('Успешно'), warn: t('Предупреждение'), error: t('Ошибка') }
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
    let revision: number | undefined
    let reading = false
    const read = async () => {
      if (reading) return
      reading = true
      const v = ++version.current
      try {
        const result = await invoke<[number, Entry[]] | null>('read_events', { traffic, revision })
        if (v !== version.current || !result) return
        revision = result[0]
        show(result[1])
      } catch {
        fail(t('Не удалось прочитать журнал'))
      } finally {
        reading = false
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
  const visible = entries.map((entry) => ({...entry, text: entry.raw ? entry.message : message(entry.message), label: message(entry.source)})).filter(
    (e) =>
      (filter !== 2 || e.level === 'warn' || e.level === 'error') &&
      (!needle ||
        [e.label, e.text, levels[e.level], stamp(e.time)].join(' ').toLowerCase().includes(needle)),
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
              ? e.text + (e.count > 1 ? ' ×' + e.count : '')
              : [clock(e), levels[e.level], e.label, e.text, e.count > 1 ? '×' + e.count : '']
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
  const exportSafe = () => {
    // All strings except the timestamps and counts are fixed backend labels.
    const rows = visible.map((e) =>
      [new Date(e.time).toISOString(), e.level, e.source, e.summary, '×' + e.count].join(' '),
    )
    const link = document.createElement('a')
    link.href = URL.createObjectURL(new Blob([rows.join('\r\n')], {type: 'text/plain;charset=utf-8'}))
    link.download = 'Veyl-' + Date.now() + '.txt'
    link.click()
    setTimeout(() => URL.revokeObjectURL(link.href), 5000)
  }
  return (
    <div className="journal">
      <div className="heading">
        <h1>{t('Журнал')}</h1>
        <button className="icon" title={t('Экспорт без личных данных')} disabled={!visible.length} onClick={exportSafe}>
          <Download />
        </button>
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
              {e.text}{e.count > 1 && <small> ×{e.count}</small>}
            </div>
          ) : (
            <div className={'entry ' + e.level} key={e.time + '-' + i}>
              <Icon size={17} aria-label={levels[e.level]} />
              <div>
                <strong>{e.label}</strong>
                {e.count > 1 && <small> ×{e.count}</small>}
                <p>{e.text}</p>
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
        {error || t('До 300 строк. Копия может содержать секреты. Для отправки используйте безопасный экспорт.')}
      </p>
    </div>
  )
})
