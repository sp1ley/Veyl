import { useI18n } from './i18n'
import { FlagName } from './Flag'
import { useEffect, useState, type ReactNode } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { Check, Copy, PenLine, Plus, RefreshCw, Trash2, X } from 'lucide-react'
import { date, description, target, type Dialog, type Group, type Operation } from './model'
import { ImportForm } from './Import'
import { Usage } from './Servers'

type Props = {
  dialog: Dialog
  groups: Group[]
  active?: string
  busy: string
  error: string
  run: (req: Operation) => void
  open: (d: Dialog | null) => void
  confirm: () => void
}
const intervals = [0, 1, 3, 6, 12, 24, 48, 72, 168]
function Field({
  label,
  value,
  update,
  placeholder = '',
  type = 'text',
  required = false,
}: {
  label: string
  value: string
  update: (v: string) => void
  placeholder?: string
  type?: string
  required?: boolean
}) {
  return (
    <label className="field">
      {label}
      <input
        type={type}
        required={required}
        value={value}
        onChange={(e) => update(e.target.value)}
        placeholder={placeholder}
        autoComplete="off"
        spellCheck={false}
      />
    </label>
  )
}
function Picker({ groups, value, set }: { groups: Group[]; value: string; set: (id: string) => void }) {
  const { t } = useI18n()
  return (
    <label className="field">
      {t('Группа')}
      <select value={value} onChange={(e) => set(e.target.value)}>
        {groups.map((g) => (
          <option key={g.id} value={g.id}>
            {g.name}
            {g.source ? t(' · подписка') : ''}
          </option>
        ))}
      </select>
    </label>
  )
}

function GroupEditor({ dialog, active, open, busy, run }: Props) {
  const { t, locale } = useI18n()
  const g = (dialog as Extract<Dialog, { type: 'group' }>).group
  const [name, rename] = useState(g?.name || '')
  const [url, setUrl] = useState('')
  const [interval, setInterval] = useState(g?.interval || 0)
  return (
    <form
      className="stack"
      onSubmit={(e) => {
        e.preventDefault()
        run({ op: 'group', id: g?.id, name, url: url.trim() || undefined, interval })
      }}
    >
      <h2>{g?.source ? t('Подписка') : g ? t('Настройки группы') : t('Создать группу')}</h2>
      <Field label={t('Название')} required value={name} update={rename} placeholder={t('Моя группа')} />
      {g?.source && (
        <>
          <div className="facts">
            <dt>{t('Источник')}</dt>
            <dd>{g.source}</dd>
            <dt>{t('Последнее обновление')}</dt>
            <dd>{g.updated ? date(g.updated, locale, true) : '—'}</dd>
            {!!g.meta.suggested && (
              <>
                <dt>{t('Интервал провайдера')}</dt>
                <dd>
                  {g.meta.suggested} {t(' ч')}
                </dd>
              </>
            )}
          </div>
          <Usage group={g} />
        </>
      )}
      <Field
        label={g?.source ? t('Заменить ссылку подписки') : t('HTTPS-подписка (необязательно)')}
        value={url}
        update={setUrl}
        placeholder={g?.source ? t('Оставьте пустым, чтобы сохранить адрес') : 'https://…'}
      />
      {(g?.source || url) && (
        <>
          <label className="field">
            {t('Автообновление')}
            <select value={interval} onChange={(e) => setInterval(+e.target.value)}>
              {intervals.map((i) => (
                <option key={i} value={i}>
                  {i ? t('Каждые ') + i + t(' ч') : t('Только вручную')}
                </option>
              ))}
            </select>
          </label>
          <p>
            {t(
              'Проверяем подписку, пока Veyl открыт и нет активного подключения. Личные серверы и правки сохраняются.',
            )}
          </p>
        </>
      )}
      <div className="actions">
        {g && (
          <button
            type="button"
            className="textDanger"
            disabled={!!busy || active === g.id}
            onClick={() => open({ type: 'remove', item: g })}
          >
            <Trash2 size={16} />
            {t('Удалить группу')}
          </button>
        )}
        <button disabled={!!busy || !name.trim()} className="primary">
          {busy || t('Сохранить')}
        </button>
      </div>
    </form>
  )
}

type Config = {
  outbounds: Array<{
    protocol: string
    settings?: Record<string, unknown>
    streamSettings?: Record<string, unknown>
    tag?: string
  }>
}
function ServerEditor({ dialog, active, busy, run, open, groups }: Props) {
  const { t, locale, message } = useI18n()
  const { p, copy } = dialog as Extract<Dialog, { type: 'server' }>
  const [name, rename] = useState(p.name + (copy ? t(' · копия') : ''))
  const [targetId, pick] = useState(p.group)
  const [page, go] = useState(copy ? 1 : 0)
  const [text, set] = useState('')
  const [changed, dirty] = useState(false)
  const [failure, fail] = useState('')
  const [index, focus] = useState(p.endpoints[0]?.index || 0)
  const [copied, mark] = useState(false)
  const readOnly = active === p.id && !copy
  useEffect(() => {
    if (!page || text) return
    let stale = false
    invoke<string>('configuration', { id: p.id })
      .then((s) => {
        if (!stale) set(s)
      })
      .catch((e) => {
        if (!stale) fail(message(String(e)))
      })
    return () => {
      stale = true
    }
  }, [page, p.id])
  let config: Config | undefined
  if (text) {
    try {
      config = JSON.parse(text)
    } catch {
      /* JSON is still being edited */
    }
  }
  const out = config?.outbounds?.[index]
  const endpoint = p.endpoints.find((e) => e.index === index)
  const settings = out?.settings
  const transport = out?.streamSettings
  const tls = transport?.realitySettings || transport?.tlsSettings
  const formField = (object: unknown, key: string, label: string, numeric = false) => {
    if (!object || typeof object !== 'object') return null
    const obj = object as Record<string, unknown>
    if (obj[key] != null && typeof obj[key] === 'object') return null
    return (
      <Field
        label={label}
        value={String(obj[key] ?? '')}
        update={(value) => {
          obj[key] = numeric && /^\d+$/.test(value) ? Number(value) : value
          set(JSON.stringify(config, null, 2))
          dirty(true)
        }}
      />
    )
  }
  const save = () => {
    fail('')
    if (changed && (!Array.isArray(config?.outbounds) || !config.outbounds.length))
      return fail(t('Проверьте JSON и массив outbounds'))
    if (
      changed &&
      config?.outbounds?.some(
        (o) => o?.settings != null && (typeof o.settings !== 'object' || Array.isArray(o.settings)),
      )
    )
      return fail(t('Поле settings должно содержать объект JSON'))
    if (
      changed &&
      config?.outbounds?.some(
        (o) =>
          o?.settings &&
          'port' in o.settings &&
          (!Number.isInteger(o.settings.port) ||
            Number(o.settings.port) < 1 ||
            Number(o.settings.port) > 65535),
      )
    )
      return fail(t('Порт должен быть числом от 1 до 65535'))
    run({ op: 'edit', id: p.id, name, input: changed ? text : undefined, target: targetId, copy: !!copy })
  }
  return (
    <div className="stack">
      <h2>{copy ? t('Копия сервера') : t('Параметры сервера')}</h2>
      <div className="seg">
        {[t('Обзор'), t('Изменить'), t('JSON Xray')].map((l, i) => (
          <button key={i} aria-pressed={page === i} onClick={() => go(i)}>
            {l}
          </button>
        ))}
      </div>
      {page === 0 ? (
        <>
          <div className="detailsTitle">
            <strong>
              <FlagName name={p.name} />
            </strong>
            <small>{description(p, locale)}</small>
          </div>
          <dl className="facts">
            <dt>{t('Группа')}</dt>
            <dd>{groups.find((g) => g.id === p.group)?.name}</dd>
            <dt>{t('Источник')}</dt>
            <dd>
              {p.managed ? t('Подписка') : t('Локальный')}
              {p.edited ? t(' · изменён') : ''}
            </dd>
            <dt>{t('Правила маршрутизации')}</dt>
            <dd>{p.rules}</dd>
          </dl>
          {p.endpoints.length > 0 && (
            <div className="endpoints">
              {p.endpoints.map((e) => (
                <div key={e.index}>
                  <strong>{target(e) || e.tag || e.protocol}</strong>
                  <small>{[e.protocol, e.network, e.security].filter(Boolean).join(' / ')}</small>
                  {e.sni && <small>SNI · {e.sni}</small>}
                  {e.flow && <small>Flow · {e.flow}</small>}
                  {e.canPin && (
                    <button
                      className="fileButton"
                      disabled={!!busy}
                      onClick={() => run({ op: 'pin', id: p.id, index: e.index })}
                    >
                      <Plus size={16} />
                      {t('Добавить отдельным сервером')}
                    </button>
                  )}
                </div>
              ))}
            </div>
          )}
          <div className="actions">
            <button
              className="textDanger"
              disabled={readOnly || !!busy}
              onClick={() => open({ type: 'remove', item: p })}
            >
              <Trash2 size={16} />
              {t('Удалить')}
            </button>
            <button className="secondary" onClick={() => open({ type: 'server', p, copy: true })}>
              <Copy />
              {t('Дублировать')}
            </button>
            <button className="primary" disabled={readOnly} onClick={() => go(1)}>
              <PenLine />
              {t('Изменить')}
            </button>
          </div>
          {readOnly && <p>{t('Для изменения активного сервера отключите соединение.')}</p>}
        </>
      ) : (
        <>
          {page === 1 ? (
            <>
              <Field label={t('Название')} value={name} update={rename} />
              {(!p.managed || copy) && <Picker groups={groups} value={targetId} set={pick} />}
              {p.endpoints.length > 1 && (
                <label className="field">
                  {t('Узел конфигурации')}
                  <select value={index} onChange={(e) => focus(+e.target.value)}>
                    {p.endpoints.map((e) => (
                      <option key={e.index} value={e.index}>
                        {target(e)} · {e.network}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {settings && typeof settings === 'object' && endpoint ? (
                <div className="gridFields">
                  {'address' in settings && formField(settings, 'address', t('Адрес'))}
                  {'port' in settings && formField(settings, 'port', t('Порт'), true)}
                  {out?.protocol === 'vless' && (
                    <>
                      {formField(settings, 'id', t('ID пользователя'))}
                      {formField(settings, 'flow', 'Flow')}
                    </>
                  )}
                  {!!tls && (
                    <>
                      {formField(tls, 'serverName', 'SNI')}
                      {formField(tls, 'fingerprint', 'Fingerprint')}
                    </>
                  )}
                  {!!transport?.realitySettings && (
                    <>
                      {formField(tls, 'publicKey', t('Публичный ключ'))}
                      {formField(tls, 'shortId', 'Short ID')}
                    </>
                  )}
                </div>
              ) : (
                <p>{text ? t('Другие параметры доступны на вкладке JSON Xray.') : t('Загрузка…')}</p>
              )}
              {p.managed && !copy && (
                <p>
                  {t(
                    'Изменения хранятся локально. Чтобы получать новые параметры провайдера, сбросьте правки.',
                  )}
                </p>
              )}
            </>
          ) : (
            <>
              <p>
                {t(
                  'Рабочий JSON содержит ключи доступа. Не публикуйте его. Входящие подключения создаются при запуске.',
                )}
              </p>
              <textarea
                className="code"
                aria-label="JSON Xray"
                value={text}
                readOnly={readOnly}
                spellCheck={false}
                onChange={(e) => {
                  set(e.target.value)
                  dirty(true)
                }}
              />
              <button
                className="fileButton"
                onClick={async () => {
                  try {
                    await navigator.clipboard.writeText(text)
                    mark(true)
                  } catch {
                    fail(t('Выделите текст и нажмите Ctrl+C'))
                  }
                }}
              >
                {copied ? <Check size={16} /> : <Copy size={16} />}
                {copied ? t('Скопировано') : t('Копировать JSON')}
              </button>
            </>
          )}
          <div className="actions">
            {p.managed && !copy && (
              <button
                className="secondary"
                disabled={!!busy || readOnly}
                onClick={() => open({ type: 'reset', p })}
              >
                <RefreshCw />
                {t('Сбросить правки')}
              </button>
            )}
            <button className="primary" disabled={!!busy || readOnly || !name.trim() || !text} onClick={save}>
              {busy || (copy ? t('Создать копию') : t('Сохранить'))}
            </button>
          </div>
        </>
      )}
      {failure && <p className="failure">{failure}</p>}
    </div>
  )
}

export function Editor(props: Props) {
  const { t } = useI18n()
  const { dialog: d, busy, error, open, confirm, run } = props
  let body: ReactNode
  if (d.type === 'import') body = <ImportForm group={d.group} run={props.run} busy={props.busy} />
  else if (d.type === 'group') body = <GroupEditor {...props} />
  else if (d.type === 'server') body = <ServerEditor {...props} />
  else {
    const del = d.type === 'remove',
      reset = d.type === 'reset',
      change = d.type === 'switch'
    const title = del
      ? 'meta' in d.item
        ? t('Удалить группу?')
        : t('Удалить сервер?')
      : reset
        ? t('Сбросить правки?')
        : change
          ? t('Переподключиться?')
          : t('Установить Xray-core?')
    const note = del
      ? d.item.name +
        ('meta' in d.item
          ? t(' и все серверы в группе будут удалены.')
          : d.item.managed
            ? t(' может появиться снова после обновления подписки.')
            : t(' будет удалён.'))
      : reset
        ? t('Вернутся название и конфигурация из последнего обновления.')
        : change
          ? t('Подключение прервётся на время переключения. Новый сервер — ') +
            d.p.name +
            ' (' +
            (d.tun ? 'TUN' : t('системный прокси')) +
            ').'
          : t(
              'Veyl скачает с GitHub официальный Xray, Wintun и обе базы Geo в папку data рядом с программой.',
            )
    body = (
      <div className="stack">
        <h2>{title}</h2>
        <p>{note}</p>
        <div className="actions">
          <button className="secondary" disabled={!!busy} onClick={() => open(null)}>
            {t('Отмена')}
          </button>
          <button
            className={del ? 'danger' : 'primary'}
            disabled={!!busy}
            onClick={() =>
              del
                ? run({ op: 'remove', id: d.item.id, group: 'meta' in d.item })
                : reset
                  ? run({ op: 'reset', id: d.p.id })
                  : confirm()
            }
          >
            {busy ||
              (del ? t('Удалить') : reset ? t('Сбросить') : change ? t('Переключить') : t('Установить'))}
          </button>
        </div>
      </div>
    )
  }
  return (
    <div className="dialogBody">
      <button title={t('Закрыть')} className="icon close" disabled={!!busy} onClick={() => open(null)}>
        <X />
      </button>
      {body}
      {error && (
        <p className="failure" role="alert">
          {error}
        </p>
      )}
    </div>
  )
}
