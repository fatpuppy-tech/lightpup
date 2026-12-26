import { useEffect, useState } from 'react'
import { useToast } from '../../../contexts/ToastContext'
import type { ScheduledJob } from '../../../lib/api'
import { api, formatDateTime } from '../../../lib/api'
import { Button } from '../../atoms/Button'
import { Card } from '../../atoms/Card'
import { Input } from '../../atoms/Input'
import { FormField } from '../../molecules/FormField'

/** Scheduled deployments of an application. */
export function CronJobs({ appId }: { appId: string }) {
  const { toast } = useToast()
  const [jobs, setJobs] = useState<ScheduledJob[]>([])
  const [name, setName] = useState('')
  const [expression, setExpression] = useState('0 3 * * *')
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    let cancelled = false
    api<ScheduledJob[]>(`/api/applications/${appId}/cron-jobs`)
      .then((list) => !cancelled && setJobs(list))
      .catch(() => !cancelled && toast('Failed to load cron jobs', 'error'))
    return () => {
      cancelled = true
    }
  }, [appId, toast])

  async function run(action: () => Promise<void>, done: string) {
    setBusy(true)
    try {
      await action()
      toast(done, 'success')
    } catch (err) {
      toast(err instanceof Error ? err.message : 'Something went wrong', 'error')
    } finally {
      setBusy(false)
    }
  }

  function add(e: React.FormEvent) {
    e.preventDefault()
    void run(async () => {
      const job = await api<ScheduledJob>(`/api/applications/${appId}/cron-jobs`, {
        method: 'POST',
        body: JSON.stringify({ name, cron_expression: expression }),
      })
      setJobs((prev) => [job, ...prev])
      setName('')
    }, 'Cron job added.')
  }

  const toggle = (job: ScheduledJob) =>
    run(
      async () => {
        const updated = await api<ScheduledJob>(`/api/cron-jobs/${job.id}`, {
          method: 'PATCH',
          body: JSON.stringify({ enabled: !job.enabled }),
        })
        setJobs((prev) => prev.map((j) => (j.id === job.id ? updated : j)))
      },
      job.enabled ? 'Job disabled.' : 'Job enabled.'
    )

  const remove = (job: ScheduledJob) =>
    run(async () => {
      await api(`/api/cron-jobs/${job.id}`, { method: 'DELETE' })
      setJobs((prev) => prev.filter((j) => j.id !== job.id))
    }, 'Cron job deleted.')

  return (
    <Card className="p-4">
      <h2 className="mb-1 text-sm font-semibold text-zinc-100">Scheduled deployments</h2>
      <p className="mb-4 text-xs text-zinc-500">
        Five fields in UTC: minute, hour, day, month, weekday (0 or 7 is Sunday). For example{' '}
        <code>0 3 * * 1</code> is Mondays at 03:00.
      </p>
      <form className="mb-4 flex flex-wrap items-end gap-3" onSubmit={add}>
        <FormField label="Name">
          <Input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Nightly rebuild"
            fullWidth={false}
            className="w-44"
          />
        </FormField>
        <FormField label="Schedule">
          <Input
            value={expression}
            onChange={(e) => setExpression(e.target.value)}
            fullWidth={false}
            className="w-36 font-mono"
          />
        </FormField>
        <Button type="submit" size="sm" disabled={busy || !name.trim() || !expression.trim()}>
          Add
        </Button>
      </form>
      {jobs.length === 0 && <p className="text-sm text-zinc-500">No cron jobs yet.</p>}
      <ul className="space-y-2">
        {jobs.map((job) => (
          <li
            key={job.id}
            className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-zinc-800 bg-zinc-900/60 px-3 py-2"
          >
            <div>
              <span className="text-sm font-medium text-zinc-100">{job.name}</span>
              <span className="ml-2 font-mono text-xs text-zinc-500">{job.cron_expression}</span>
              {!job.enabled && <span className="ml-2 text-xs text-zinc-500">(disabled)</span>}
              {job.last_run_at && (
                <div className="mt-0.5 text-[11px] text-zinc-500">
                  Last run: {formatDateTime(job.last_run_at)}
                </div>
              )}
            </div>
            <div className="flex gap-2">
              <Button variant="outline" size="sm" disabled={busy} onClick={() => toggle(job)}>
                {job.enabled ? 'Disable' : 'Enable'}
              </Button>
              <Button variant="outline" size="sm" disabled={busy} onClick={() => remove(job)}>
                Delete
              </Button>
            </div>
          </li>
        ))}
      </ul>
    </Card>
  )
}
