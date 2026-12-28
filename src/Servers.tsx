import { country, Flag, FlagName } from './Flag'
import { ImportForm } from './Import'
import { memo, useMemo, useState } from 'react'
import {
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  Ellipsis,
  FolderPlus,
  PanelLeft,
  Globe2,
  Link2,
  Network,
  Plus,
  RefreshCw,
  Search,
  Star,
  Timer,
  LoaderCircle,
  X,
} from 'lucide-react'
import {
  bytes,
  date,
  description,
  target,
  testable,
  type Group,
  type Profile,
  type Dialog,
  type Latencies,
  type Operation,
} from './model'

export function Emblem({ p }: { p: Profile }) {
  const match = country(p.name)
  if (match)
    return (
      <span className="emblem hasFlag">
        <Flag code={match.key} />
      </span>
    )
  return (
    <span
      className={
        'emblem ' + (p.balanced ? 'balanced' : p.endpoints[0]?.security === 'REALITY' ? 'reality' : '')
      }
    >
      {p.balanced ? <Network size={20} /> : <Globe2 size={20} />}
    </span>
  )
}
export function Delay({ value, detailed = false }: { value: Latencies[string]; detailed?: boolean }) {
  if (value === 'loading') return <LoaderCircle size={15} className="spin" />
  if (!value) return <Timer size={17} />
  const { ms, online, checked, reason } = value
  const hint =
    checked > 1
      ? 'Ответили ' + online + ' из ' + checked + ' · минимальная задержка TCP'
      : reason || 'Задержка TCP'
  if (ms === null)
    return (
      <small className="unreachable" title={hint}>
        {detailed && checked === 1 ? reason || 'Нет ответа' : 'Нет ответа'}
      </small>
    )
  return (
    <small title={hint} className={'latency ' + (ms > 250 ? 'slow' : ms > 120 ? 'medium' : '')}>
      {checked > 1 ? (detailed ? online + ' из ' + checked + ' · мин. ' : 'от ') : ''}
      {ms} мс
    </small>
  )
}

export function Usage({ group: g }: { group: Group }) {
  const { used, total, expire } = g.meta
  if (used === null && total === null && !expire) return null
  return (
    <div className="usage">
      <div>
        <span>
          {used !== null ? bytes(used) : ''}
          {total !== null ? (used === null ? 'Лимит ' : ' / ') + (total ? bytes(total) : '∞') : ''}
        </span>
        {expire && (
          <span className={expire * 1000 < Date.now() ? 'expired' : ''}>
            {expire * 1000 < Date.now() ? 'Истекла ' : 'До '}
            {date(expire)}
          </span>
        )}
      </div>
      {!!total && used !== null && <progress value={Math.min(used, total)} max={total} />}
    </div>
  )
}

type Props = {
  onCollapse: () => void
  profiles: Profile[]
  groups: Group[]
  current?: Profile
  busy: string
  active?: string
  latencies: Latencies
  testing: boolean
  open: (d: Dialog) => void
  select: (p: Profile) => void
  run: (req: Operation) => void
  ping: (items: Profile[]) => void
}
export const Servers = memo(function Servers({
  onCollapse,
  profiles,
  groups,
  current,
  busy,
  active,
  open,
  select,
  run,
  ping,
  latencies,
  testing,
}: Props) {
  const [query, filter] = useState('')
  const [stars, onlyStars] = useState(false)
  const [sort, order] = useState('default')
  const [fold, toggle] = useState<Set<string>>(new Set())
  const visible = useMemo(() => {
    const term = query.trim().toLowerCase()
    const names = new Map(groups.map((g) => [g.id, g.name + ' ' + (g.source || '')]))
    const data = profiles.filter(
      (p) =>
        (!stars || p.favorite) &&
        (!term ||
          [
            p.name,
            names.get(p.group),
            description(p),
            ...p.endpoints.map((e) => target(e) + ' ' + (e.sni || '')),
          ]
            .join(' ')
            .toLowerCase()
            .includes(term)),
    )
    if (sort === 'name') data.sort((a, b) => a.name.localeCompare(b.name, 'ru', { numeric: true }))
    if (sort === 'ping') {
      const ms = (id: string) => {
        const v = latencies[id]
        return v && v !== 'loading' ? (v.ms ?? Infinity) : Infinity
      }
      data.sort((a, b) => ms(a.id) - ms(b.id))
    }
    return data
  }, [profiles, groups, query, stars, sort, latencies])
  const buckets = useMemo(() => Map.groupBy(visible, (p) => p.group), [visible])
  const reset = () => {
    filter('')
    onlyStars(false)
    toggle(new Set())
  }
  return (
    <section className="browser">
      <div className="tools">
        <div className="serverTitle">
          <h1>Серверы</h1>
          <span className="counter">{profiles.length || ''}</span>
          <button
            className="icon"
            title="Создать группу"
            aria-label="Создать группу"
            onClick={() => open({ type: 'group' })}
          >
            <FolderPlus />
          </button>
          {!!groups.length && (
            <button
              className="primary"
              onClick={() => {
                reset()
                open({ type: 'import' })
              }}
            >
              <Plus />
              Добавить
            </button>
          )}
          <button className="icon" title="Скрыть серверы" aria-expanded={true} onClick={onCollapse}>
            <PanelLeft />
          </button>
        </div>
        {!!groups.length && (
          <div className="toolbar">
            <label className="search">
              <Search size={17} />
              <input
                aria-label="Поиск серверов"
                placeholder="Поиск серверов"
                value={query}
                onChange={(e) => filter(e.target.value)}
              />
              {query && (
                <button aria-label="Очистить" onClick={() => filter('')}>
                  <X size={15} />
                </button>
              )}
            </label>
            <button
              className="icon tool"
              aria-pressed={stars}
              title="Только избранные"
              onClick={() => onlyStars(!stars)}
            >
              <Star fill={stars ? 'currentColor' : 'none'} />
            </button>
            <label className="icon tool sorter" title="Сортировка" data-on={sort !== 'default'}>
              <ChevronsUpDown />
              <select aria-label="Сортировка" value={sort} onChange={(e) => order(e.target.value)}>
                <option value="default">Как в подписке</option>
                <option value="name">По названию</option>
                <option value="ping">По задержке</option>
              </select>
            </label>
            <button
              className="icon tool"
              title="Проверить TCP-задержку видимых серверов"
              disabled={!testing && !visible.some(testable)}
              onClick={() => ping(visible)}
            >
              {testing ? <X /> : <Timer />}
            </button>
          </div>
        )}
      </div>
      <div className={'list' + (!groups.length ? ' initial' : '')}>
        {!groups.length ? (
          <div className="welcome">
            <div className="welcomeMark">
              <Link2 size={26} />
            </div>
            <h2>Добавьте первый сервер</h2>
            <ImportForm busy={busy} run={run} inline />
          </div>
        ) : !visible.length && (query || stars) ? (
          <div className="empty">
            <Search />
            <h2>Серверы не найдены</h2>
            <button className="secondary" onClick={reset}>
              Сбросить фильтры
            </button>
          </div>
        ) : null}
        {groups.map((g) => {
          const items = buckets.get(g.id) || []
          if (!items.length && (query || stars)) return null
          const closed = fold.has(g.id) && !query
          return (
            <section key={g.id} className="cluster">
              <div className="clusterHead">
                <button
                  className="folder"
                  aria-expanded={!closed}
                  onClick={() =>
                    toggle((old) => {
                      const n = new Set(old)
                      if (n.has(g.id)) n.delete(g.id)
                      else n.add(g.id)
                      return n
                    })
                  }
                >
                  {closed ? <ChevronRight size={17} /> : <ChevronDown size={17} />}
                  <span className="info">
                    <strong title={g.name}>
                      <FlagName name={g.name} />
                    </strong>
                    {g.source && (
                      <small>
                        {g.updated ? date(g.updated, true) : g.source} ·{' '}
                        {g.interval ? 'Каждые ' + g.interval + ' ч' : 'Вручную'}
                      </small>
                    )}
                  </span>
                  <span className="counter">{items.length}</span>
                </button>
                {g.source && (
                  <button
                    className="icon"
                    disabled={!!busy || (current?.group === g.id && !!active)}
                    title="Обновить подписку"
                    onClick={() => run({ op: 'refresh', id: g.id })}
                  >
                    <RefreshCw />
                  </button>
                )}
                <button
                  className="icon"
                  disabled={testing || !items.some(testable)}
                  title="Проверить TCP-задержку группы"
                  onClick={() => ping(items)}
                >
                  <Timer />
                </button>
                <button
                  className="icon"
                  title="Добавить серверы в эту группу"
                  onClick={() => {
                    reset()
                    open({ type: 'import', group: g })
                  }}
                >
                  <Plus />
                </button>
                <button
                  className="icon"
                  title="Настройки группы"
                  onClick={() => open({ type: 'group', group: g })}
                >
                  <Ellipsis />
                </button>
              </div>
              {!closed && (
                <>
                  <Usage group={g} />
                  {!items.length && (
                    <button className="append" onClick={() => open({ type: 'import', group: g })}>
                      <Plus size={16} />
                      Добавить серверы
                    </button>
                  )}
                  {items.map((p) => (
                    <div key={p.id} className={'server' + (current?.id === p.id ? ' chosen' : '')}>
                      <button
                        className="pick"
                        aria-pressed={current?.id === p.id}
                        title={target(p.endpoints[0]) || p.name}
                        onClick={() => select(p)}
                      >
                        <Emblem p={p} />
                        <span className="info">
                          <strong>
                            <FlagName name={p.name} compact />
                          </strong>
                          <small>
                            {description(p)}
                            {p.edited ? ' · изменён' : g.source && !p.managed ? ' · свой' : ''}
                          </small>
                        </span>
                        {active === p.id && <i className="activeDot" />}
                      </button>
                      {testable(p) && (
                        <button
                          className="ping"
                          disabled={testing || latencies[p.id] === 'loading'}
                          title="Проверить TCP-задержку"
                          onClick={() => ping([p])}
                        >
                          <Delay value={latencies[p.id]} />
                        </button>
                      )}
                      <button
                        className="icon star"
                        title={p.favorite ? 'Убрать из избранного' : 'В избранное'}
                        aria-pressed={p.favorite}
                        disabled={!!busy}
                        onClick={() => run({ op: 'favorite', id: p.id })}
                      >
                        <Star fill={p.favorite ? 'currentColor' : 'none'} />
                      </button>
                      <button
                        className="icon inspect"
                        title="Просмотр и изменение"
                        aria-label={'Параметры ' + p.name}
                        onClick={() => open({ type: 'server', p })}
                      >
                        <ChevronRight />
                      </button>
                    </div>
                  ))}
                </>
              )}
            </section>
          )
        })}
      </div>
    </section>
  )
})
