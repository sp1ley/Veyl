import { useI18n } from './i18n'
import { invoke } from '@tauri-apps/api/core'
import { Route } from 'lucide-react'
import { useEffect, useState } from 'react'

export function Bypass({ active, busy }: { active: boolean; busy: boolean }) {
  const { t, message } = useI18n()
  const [saved, setSaved] = useState<string>()
  const [text, setText] = useState('')
  const [error, setError] = useState('')
  const [saving, setSaving] = useState(false)
  const [confirmed, setConfirmed] = useState(false)
  const show = (sites: string[]) => {
    const value = sites.join('\n')
    setText(value)
    setSaved(value)
  }
  useEffect(() => {
    invoke<string[]>('bypass_sites')
      .then(show)
      .catch((e) => setError(String(e)))
  }, [])
  const save = async () => {
    setSaving(true)
    setError('')
    try {
      show(await invoke<string[]>('save_bypass', { input: text }))
      setConfirmed(true)
    } catch (e) {
      setError(String(e))
    } finally {
      setSaving(false)
    }
  }
  return (
    <div className="row bypass">
      <Route />
      <div className="info">
        <strong>{t('Прямое подключение')}</strong>
        <small id="bypassHint">{t('Трафик для этих доменов и их поддоменов идёт в обход VPN.')}</small>
        <textarea
          aria-label={t('Прямое подключение')}
          aria-describedby="bypassHint"
          placeholder={'tiktok\nexample.org'}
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
                  : t('По одному домену в строке'))}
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
