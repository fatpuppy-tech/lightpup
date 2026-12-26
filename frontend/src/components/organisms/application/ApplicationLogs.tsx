import { useEffect, useState } from 'react'
import { api } from '../../../lib/api'
import { Card } from '../../atoms/Card'
import { LogViewer } from '../../molecules/LogViewer'

/** Output of the running application, refreshed while visible. */
export function ApplicationLogs({ appId }: { appId: string }) {
  const [logs, setLogs] = useState('')
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    let timer: ReturnType<typeof setTimeout>
    async function refresh() {
      try {
        const result = await api<{ logs: string }>(`/api/applications/${appId}/logs?tail=500`)
        if (cancelled) return
        setLogs(result.logs)
        setError(null)
      } catch (err) {
        if (cancelled) return
        setError(err instanceof Error ? err.message : 'Failed to load logs')
      }
      timer = setTimeout(refresh, 3000)
    }
    void refresh()
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [appId])

  return (
    <Card className="p-4">
      {error && <p className="mb-2 text-xs text-red-400">{error}</p>}
      <LogViewer title="Application logs" text={logs} filename="application-logs.txt" />
    </Card>
  )
}
