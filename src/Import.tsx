import { useI18n } from './i18n'
import { useRef, useState } from 'react'
import { FileUp, LoaderCircle } from 'lucide-react'
import type { Group, Operation } from './model'

export function ImportForm({
  group,
  busy,
  run,
  inline = false,
}: {
  group?: Group
  busy: string
  run: (request: Operation) => void
  inline?: boolean
}) {
  const { t } = useI18n()
  const [raw, setRaw] = useState('')
  const [file, setFile] = useState('')
  const [error, fail] = useState('')
  const chooser = useRef<HTMLInputElement>(null)
  const sub = /^https?:\/\//i.test(raw.trim())
  const submit = () => {
    if (!raw.trim() || busy) return
    run({ op: 'import', input: raw.trim(), group: sub ? undefined : group?.id, name: '' })
  }
  return (
    <form
      className="stack importForm"
      onSubmit={(e) => {
        e.preventDefault()
        submit()
      }}
    >
      {!inline && <h2>{group ? t('Добавить в группу') : t('Добавить серверы')}</h2>}
      {group && <p>{sub ? t('Подписка откроется в отдельной группе.') : group.name}</p>}
      <textarea
        autoFocus={!inline}
        aria-label={t('Ссылка или JSON')}
        spellCheck={false}
        value={raw}
        disabled={!!busy}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
            e.preventDefault()
            submit()
          }
        }}
        onChange={(e) => {
          setRaw(e.target.value)
          setFile('')
          fail('')
        }}
        placeholder={t('Вставьте ссылку на подписку, VLESS или JSON')}
      />
      <input
        type="file"
        ref={chooser}
        hidden
        accept=".json,.txt"
        onChange={async (e) => {
          const f = e.target.files?.[0]
          e.target.value = ''
          if (!f) return
          setFile('')
          setRaw('')
          if (f.size > 4194304) return fail(t('Файл больше 4 МБ'))
          try {
            const value = await f.text()
            if (!value.trim()) return fail(t('Файл пуст'))
            setRaw(value)
            setFile(f.name)
            fail('')
          } catch {
            fail(t('Не удалось прочитать файл'))
          }
        }}
      />
      {error && (
        <p className="failure" role="alert">
          {error}
        </p>
      )}
      <div className="importActions">
        <button
          type="button"
          className="fileButton"
          disabled={!!busy}
          title={t('Выбрать файл JSON или TXT')}
          onClick={() => chooser.current?.click()}
        >
          <FileUp size={17} />
          <span>{file || t('Выбрать файл')}</span>
        </button>
        <button className="primary" disabled={!!busy || !raw.trim()}>
          {busy && <LoaderCircle className="spin" />}
          {busy || t('Добавить')}
        </button>
      </div>
    </form>
  )
}
