import { useI18n } from './i18n'
import appIcon from '../src-tauri/icons/64x64.png'
import { useEffect, useState } from 'react'
import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { CloudDownload, Copy, ListFilter, Minus, PanelLeft, Power, Settings, Square, X } from 'lucide-react'

export function TitleBar({
  tab,
  go,
  collapsed,
  toggle,
  outdated,
  appUpdate,
  onError,
}: {
  tab: number
  go: (tab: number) => void
  collapsed: boolean
  toggle: () => void
  outdated: boolean
  appUpdate?: string | null
  onError: (msg: string) => void
}) {
  const { t } = useI18n()
  const tabs = [
    [0, t('Подключение'), Power],
    [3, t('Журнал'), ListFilter],
    [1, t('Обновления'), CloudDownload],
    [2, t('Настройки'), Settings],
  ] as const
  const [maximized, setMaximized] = useState(false)
  useEffect(() => {
    if (!isTauri()) return
    const update = () => {
      void getCurrentWindow()
        .isMaximized()
        .then(setMaximized)
        .catch(() => {})
    }
    update()
    window.addEventListener('resize', update)
    return () => window.removeEventListener('resize', update)
  }, [])
  const action = async (type: 'minimize' | 'toggleMaximize' | 'close') => {
    if (!isTauri()) return
    try {
      const win = getCurrentWindow()
      await win[type]()
      if (type === 'toggleMaximize') setMaximized(await win.isMaximized())
    } catch {
      onError(t('Не удалось изменить состояние окна'))
    }
  }
  return (
    <div className="titleBar" data-tauri-drag-region="">
      <div className="identity" data-tauri-drag-region="">
        <img
          className="appIcon"
          data-tauri-drag-region=""
          src={appIcon}
          width={23}
          height={23}
          alt=""
          draggable={false}
        />
        <strong data-tauri-drag-region="">Veyl</strong>
        {collapsed && (
          <button className="icon" aria-expanded={false} title={t('Показать серверы')} onClick={toggle}>
            <PanelLeft />
          </button>
        )}
      </div>
      <nav aria-label={t('Разделы')} data-tauri-drag-region="">
        {tabs.map(([id, name, Icon]) => (
          <button
            key={id}
            title={id === 1 && appUpdate ? t('Доступна Veyl ') + appUpdate : name}
            aria-label={name}
            aria-current={tab === id ? 'page' : undefined}
            onClick={() => go(id)}
          >
            <Icon size={16} />
            <span>{id === 1 && appUpdate ? t('Обновить · ') + appUpdate : name}</span>
            {id === 1 && outdated && <i className="badge" />}
          </button>
        ))}
      </nav>
      <div className="winButtons">
        <button title={t('Свернуть')} onClick={() => action('minimize')}>
          <Minus />
        </button>
        <button
          title={maximized ? t('Восстановить') : t('Развернуть')}
          onClick={() => action('toggleMaximize')}
        >
          {maximized ? <Copy /> : <Square />}
        </button>
        <button title={t('Свернуть в трей')} onClick={() => action('close')}>
          <X />
        </button>
      </div>
    </div>
  )
}
