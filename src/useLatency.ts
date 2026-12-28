import { useEffect, useRef, useState } from 'react'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { testable, type Latencies, type Measurement, type Profile } from './model'

export function useLatency(current: Profile | undefined, loaded: boolean, fail: (message: string) => void) {
  const [latencies, measure] = useState<Latencies>({})
  const [testing, test] = useState(false)
  const running = useRef(false)
  const cancel = useRef(false)
  const requests = useRef(new Map<string, number>())
  const next = useRef(0)

  // A slow previous request must not replace a more recent measurement.
  const batch = async (ids: string[]) => {
    if (!isTauri() || !ids.length) return
    const serial = ++next.current
    for (const id of ids) requests.current.set(id, serial)
    measure((old) => ({ ...old, ...Object.fromEntries(ids.map((id) => [id, 'loading' as const])) }))
    let values: Record<string, Measurement> = {}
    try {
      values = await invoke<Record<string, Measurement>>('latency', { ids })
    } catch (e) {
      fail(String(e))
    }
    const patch: Latencies = {}
    for (const id of ids) {
      if (requests.current.get(id) !== serial) continue
      requests.current.delete(id)
      patch[id] = values?.[id]
    }
    measure((old) => ({ ...old, ...patch }))
  }
  const ping = async (items: Profile[]) => {
    if (running.current) {
      cancel.current = true
      return
    }
    const ids = items.filter(testable).map((p) => p.id)
    if (ids.length === 1) return batch(ids)
    if (!ids.length) return
    running.current = true
    cancel.current = false
    test(true)
    try {
      for (let i = 0; i < ids.length && !cancel.current; i += 6) await batch(ids.slice(i, i + 6))
    } finally {
      running.current = false
      test(false)
    }
  }
  const id = loaded && current && testable(current) ? current.id : undefined
  const destination = id ? JSON.stringify(current?.endpoints) : ''
  useEffect(() => {
    if (!id) return
    const handle = setTimeout(() => {
      if (!requests.current.has(id)) void batch([id])
    }, 160)
    return () => clearTimeout(handle)
  }, [id, destination])
  return {
    latencies,
    testing,
    ping,
    recheck: (p: Profile) => {
      if (testable(p)) void batch([p.id])
    },
  }
}
