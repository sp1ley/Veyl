import { createContext, useContext } from 'react'
import en from './en.json'
import type { Locale } from './model'

type Key = keyof typeof en

// Only translate messages produced by Veyl. Server names, subscription data
// and raw traffic records must remain unchanged.
function englishMessage(text: string): string {
  if (Object.hasOwn(en, text)) return en[text as Key]
  if (text.includes(' · ')) return text.split(' · ').map(englishMessage).join(' · ')
  if (text.startsWith('HTTP ')) {
    const status = text.match(/^HTTP \d+\. /)?.[0]
    if (status) return status + englishMessage(text.slice(status.length))
  }
  return text
    .replace(/^Запуск Veyl /, en['Запуск Veyl '])
    .replace(/^Установлена версия /, 'Installed version ')
    .replace(/^Ошибка JSON в строке (\d+)$/, 'JSON error on line $1')
    .replace(/^Сервер ответил за (\d+) мс$/, 'Server responded in $1 ms')
    .replace(/^Узлы балансировщика$/, 'Load balancer nodes')
    .replace(/^ответили (\d+) из (\d+)$/, '$1 of $2 responded')
    .replace(/^минимум (\d+) мс$/, 'minimum $1 ms')
    .replace(/^загружено (\d+)$/, 'imported $1')
    .replace(/^пропущено (\d+)$/, 'skipped $1')
    .replace(
      /^Трей недоступен. Закрытие завершит Veyl. /,
      'Tray unavailable. Closing the window will quit Veyl. ',
    )
}

function createTranslations(locale: Locale) {
  return {
    locale,
    t: (key: Key): string => (locale === 'ru' ? key : en[key]),
    message: locale === 'ru' ? (text: string) => text : englishMessage,
  }
}

export const translations = { ru: createTranslations('ru'), en: createTranslations('en') }
export const LanguageContext = createContext(translations.ru)
export const useI18n = () => useContext(LanguageContext)
