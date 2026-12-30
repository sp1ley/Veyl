import { useI18n } from './i18n'
import { invoke } from '@tauri-apps/api/core'
import { AppWindow, Route } from 'lucide-react'
import { useEffect, useState } from 'react'

type Props = { active: boolean; busy: boolean; tun: boolean }

export function Bypass(props: Props) {
  return (
    <>
      <BypassList kind="sites" {...props} />
      <BypassList kind="apps" {...props} />
    </>
  )
}

function BypassList({ active, busy, tun, kind }: Props & { kind: 'sites' | 'apps' }) {
  const { t, message } = useI18n()
  const apps = kind === 'apps'
  const title = apps ? t('Приложения в обход VPN') : t('Прямое подключение')
  const hint = apps
    ? tun
      ? t('В TUN трафик указанных процессов идёт напрямую. Учитывается регистр букв.')
      : t('Правило действует только на подключения через системный прокси. Учитывается регистр букв.')
    : t('В обход VPN пойдут домены с поддоменами (example.org) и группы GeoSite (google).')
  const [saved, setSaved] = useState<string>()
  const [text, setText] = useState('')
  const [error, setError] = useState('')
  const [saving, setSaving] = useState(false)
  const [confirmed, setConfirmed] = useState(false)
  const show = (entries: string[]) => {
    const value = entries.join('\n')
    setText(value)
    setSaved(value)
  }
  useEffect(() => {
    invoke<string[]>('bypass_list', { kind })
      .then(show)
      .catch((e) => setError(String(e)))
  }, [kind])
  const save = async () => {
    setSaving(true)
    setError('')
    try {
      show(await invoke<string[]>('save_bypass', { kind, input: text }))
      setConfirmed(true)
    } catch (e) {
      setError(String(e))
    } finally {
      setSaving(false)
    }
  }
  return (
    <div className="row bypass">
      {apps ? <AppWindow /> : <Route />}
      <div className="info">
        <strong><label htmlFor={kind}>{title}</label></strong>
        <small id={kind + 'Hint'}>{hint}</small>
        <textarea
          id={kind}
          aria-describedby={kind + 'Hint'}
          placeholder={apps ? 'Discord.exe' : 'example.org\ngoogle'}
          rows={3}
          spellCheck={false}
          disabled={saved === undefined || saving}
          value={text}
          onChange={(e) => {
            setText(e.target.value)
            setError('')
            setConfirmed(false)
          }}
        />
        <div className="actions">
          <small role="status" className={error ? 'failure' : undefined}>
            {message(error) ||
              (confirmed
                ? active
                  ? t('Сохранено. Переподключитесь, чтобы применить.')
                  : t('Сохранено')
                : active
                  ? t('Изменения вступят в силу при переподключении')
                  : apps ? t('По одному имени .exe в строке') : t('По одной записи в строке'))}
          </small>
          <button
            className="primary"
            disabled={saving || busy || saved === undefined || saved === text}
            onClick={save}
          >
            {saving ? t('Сохраняем…') : t('Сохранить')}
          </button>
        </div>
      </div>
    </div>
  )
}
