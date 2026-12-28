import appIcon from '../src-tauri/icons/64x64.png'
import { useEffect, useState } from 'react'
import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { CloudDownload, Copy, ListFilter, Minus, PanelLeft, Power, Settings, Square, X } from 'lucide-react'

const tabs = [
  [0, 'Подключение', Power],
  [3, 'Журнал', ListFilter],
  [1, 'Обновления', CloudDownload],
  [2, 'Настройки', Settings],
] as const

export function TitleBar({
  tab,
  go,
  collapsed,
  toggle,
  outdated,
  onError,
}: {
  tab: number
  go: (tab: number) => void
  collapsed: boolean
  toggle: () => void
  outdated: boolean
  onError: (msg: string) => void
}) {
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
      onError('Не удалось изменить состояние окна')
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
        <strong data-tauri-drag-region="">PonyX</strong>
        {collapsed && (
          <button className="icon" aria-expanded={false} title="Показать серверы" onClick={toggle}>
            <PanelLeft />
          </button>
        )}
      </div>
      <nav aria-label="Разделы" data-tauri-drag-region="">
        {tabs.map(([id, name, Icon]) => (
          <button
            key={id}
            title={name}
            aria-label={name}
            aria-current={tab === id ? 'page' : undefined}
            onClick={() => go(id)}
          >
            <Icon size={16} />
            <span>{name}</span>
            {id === 1 && outdated && <i className="badge" />}
          </button>
        ))}
      </nav>
      <div className="winButtons">
        <button title="Свернуть" onClick={() => action('minimize')}>
          <Minus />
        </button>
        <button title={maximized ? 'Восстановить' : 'Развернуть'} onClick={() => action('toggleMaximize')}>
          {maximized ? <Copy /> : <Square />}
        </button>
        <button title="Закрыть" onClick={() => action('close')}>
          <X />
        </button>
      </div>
    </div>
  )
}
