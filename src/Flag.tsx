import { Fragment } from 'react'
import { useI18n } from './i18n'
import type { Locale } from './model'

const files = import.meta.glob<string>('../node_modules/flag-icons/flags/4x3/??.svg', {
  import: 'default',
  query: '?url&no-inline',
  eager: true,
})
const icons = new Map(Object.entries(files).map(([file, url]) => [file.slice(-6, -4), url]))
const symbols = /[\u{1F1E6}-\u{1F1FF}]{2}/gu
const codeFor = (flag: string) =>
  Array.from(flag)
    .map((c) => String.fromCharCode(c.codePointAt(0)! - 127365))
    .join('')
const countries = {
  ru: new Intl.DisplayNames(['ru'], { type: 'region' }),
  en: new Intl.DisplayNames(['en'], { type: 'region' }),
}

export function country(name: string, locale: Locale) {
  const match = name.match(symbols)?.find((s) => icons.has(codeFor(s)))
  const prefix = name.match(/^\s*(?:\[([A-Z]{2})\]|([A-Z]{2}))(?=[\s·|⚡-])/)
  const key = match ? codeFor(match) : (prefix?.[1] || prefix?.[2])?.toLowerCase()
  if (!key || !icons.has(key)) return
  const label = name
    .replace(match ?? prefix![0], '')
    .replace(/^\s*[·|\-]\s*/, '')
    .trim()
  return { key, label: label || countries[locale].of(key.toUpperCase()) || name }
}

export function Flag({ code }: { code: string }) {
  const { locale } = useI18n()
  return (
    <img
      draggable={false}
      className="flag"
      alt={countries[locale].of(code.toUpperCase())}
      src={icons.get(code)}
    />
  )
}

export function FlagName({ name, compact = false }: { name: string; compact?: boolean }) {
  const { locale } = useI18n()
  const text = compact ? (country(name, locale)?.label ?? name) : name
  const pieces = text.split(/([\u{1F1E6}-\u{1F1FF}]{2})/u)
  return (
    <>
      {pieces.map((part, i) => {
        const code = i % 2 ? codeFor(part) : ''
        return <Fragment key={i}>{icons.has(code) ? <Flag code={code} /> : part}</Fragment>
      })}
    </>
  )
}
