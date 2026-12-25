import { useCallback, useEffect, useState } from 'react'
import { useToast } from '../../../contexts/ToastContext'
import type { Backup, BackupOverview } from '../../../lib/api'
import { api, formatDateTime } from '../../../lib/api'
import { formatSize } from '../../../lib/formatSize'
import { Button } from '../../atoms/Button'
import { Card } from '../../atoms/Card'
import { Input } from '../../atoms/Input'
import { ConfirmModal } from '../../molecules/ConfirmModal'
import { FormField } from '../../molecules/FormField'

const KINDS: Record<string, string> = {
  manual: 'Manual',
  scheduled: 'Automatic',
  before_restore: 'Before a restore',
}

const inProgress = (b: Backup) =>
  b.status === 'running' || b.restore_status === 'running' || b.remote_status === 'uploading'

/** Backups of the application's database and volumes. */
export function Backups({ appId, appName }: { appId: string; appName: string }) {
  const { toast } = useToast()
  const [data, setData] = useState<BackupOverview | null>(null)
  const [schedule, setSchedule] = useState('')
  const [keep, setKeep] = useState('7')
  const [busy, setBusy] = useState(false)
  const [asking, setAsking] = useState<{ action: 'restore' | 'delete'; backup: Backup } | null>(null)
  const base = `/api/applications/${appId}/backups`

  const load = useCallback(async () => {
    const next = await api<BackupOverview>(base)
    setData(next)
    return next
  }, [base])

  useEffect(() => {
    load()
      .then((next) => {
        setSchedule(next.schedule ?? '')
        setKeep(String(next.keep))
      })
      .catch(() => toast('Failed to load backups', 'error'))
  }, [load, toast])

  const working = data?.backups.some(inProgress) ?? false
  useEffect(() => {
    if (!working) return
    const interval = setInterval(() => void load().catch(() => {}), 2000)
    return () => clearInterval(interval)
  }, [working, load])

  async function run(action: () => Promise<unknown>, done: string) {
    setBusy(true)
    try {
      await action()
      await load()
      toast(done, 'success')
    } catch (err) {
      toast(err instanceof Error ? err.message : 'Something went wrong', 'error')
    } finally {
      setBusy(false)
      setAsking(null)
    }
  }

  function save(e: React.FormEvent) {
    e.preventDefault()
    void run(
      () =>
        api(`${base}/settings`, {
          method: 'PUT',
          body: JSON.stringify({ schedule: schedule.trim() || null, keep: Number(keep) }),
        }),
      schedule.trim() ? 'Automatic backups are on.' : 'Automatic backups are off.'
    )
  }

  const upload = (backup: Backup) =>
    run(() => api(`${base}/${backup.id}/upload`, { method: 'POST' }), 'Upload started.')

  if (!data) return <p className="text-sm text-zinc-500">Loading backups…</p>

  return (
    <div className="space-y-4">
      <ConfirmModal
        open={asking?.action === 'restore'}
        title="Restore backup"
        message={
          asking && (
            <>
              <p className="font-semibold text-rose-400">
                This replaces the current data with the data of{' '}
                {formatDateTime(asking.backup.created_at)}.
              </p>
              <p className="mt-2">
                The application is stopped meanwhile. LightPup backs up the current data first, so
                you can go back.
              </p>
            </>
          )
        }
        confirmText={appName}
        confirmLabel="Restore"
        variant="danger"
        onConfirm={() =>
          asking &&
          run(() => api(`${base}/${asking.backup.id}/restore`, { method: 'POST' }), 'Restore started.')
        }
        onCancel={() => setAsking(null)}
        loading={busy}
      />
      <ConfirmModal
        open={asking?.action === 'delete'}
        title="Delete backup"
        message="The files of this backup are deleted. This cannot be undone."
        confirmLabel="Delete backup"
        variant="danger"
        onConfirm={() =>
          asking &&
          run(() => api(`${base}/${asking.backup.id}`, { method: 'DELETE' }), 'Backup deleted.')
        }
        onCancel={() => setAsking(null)}
        loading={busy}
      />

      <Card className="p-4">
        <h2 className="mb-1 text-sm font-semibold text-zinc-100">Automatic backups</h2>
        <p className="mb-4 text-xs text-zinc-500">
          The schedule has five fields in UTC: minute, hour, day, month, weekday. For example{' '}
          <code>0 3 * * *</code> is every day at 03:00. Leave it empty to turn backups off.
        </p>
        <form className="flex flex-wrap items-end gap-3" onSubmit={save}>
          <FormField label="Schedule">
            <Input
              value={schedule}
              onChange={(e) => setSchedule(e.target.value)}
              placeholder="Off"
              fullWidth={false}
              className="w-36 font-mono"
            />
          </FormField>
          <FormField label="Backups to keep">
            <Input
              type="number"
              min={1}
              max={365}
              required
              value={keep}
              onChange={(e) => setKeep(e.target.value)}
              fullWidth={false}
              className="w-24"
            />
          </FormField>
          <Button type="submit" size="sm" disabled={busy}>
            Save
          </Button>
        </form>
      </Card>

      <Card className="p-4">
        <div className="mb-4 flex items-start justify-between gap-4">
          <div>
            <h2 className="mb-1 text-sm font-semibold text-zinc-100">Backups</h2>
            <p className="text-xs text-zinc-500">
              Contain the database and all volumes.{' '}
              {data.storage
                ? 'They are stored on this server and in the backup storage.'
                : 'They are only stored on this server. An admin can set up a backup storage in the settings.'}{' '}
              Containers are paused while their volumes are copied.
            </p>
          </div>
          <Button
            size="sm"
            className="shrink-0"
            disabled={busy || working || data.problem !== null}
            onClick={() => run(() => api(base, { method: 'POST' }), 'Backup started.')}
          >
            Back up now
          </Button>
        </div>
        {data.problem && <p className="mb-3 text-sm text-amber-400">{data.problem}</p>}
        {data.backups.length === 0 && <p className="text-sm text-zinc-500">No backups yet.</p>}
        <ul className="space-y-2">
          {data.backups.map((backup) => (
            <li
              key={backup.id}
              className="rounded-md border border-zinc-800 bg-zinc-900/60 px-3 py-2 text-xs text-zinc-500"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <span className="text-sm font-medium text-zinc-100">
                    {formatDateTime(backup.created_at)}
                  </span>
                  <span className="ml-2">{KINDS[backup.kind] ?? backup.kind}</span>
                  {backup.status === 'success' && (
                    <span className="ml-2">{formatSize(backup.size)}</span>
                  )}
                  {backup.status === 'running' && (
                    <span className="ml-2 text-amber-400">Backing up…</span>
                  )}
                </div>
                <div className="flex gap-2">
                  {data.storage && backup.status === 'success' && !backup.remote_status && (
                    <Button variant="outline" size="sm" disabled={busy} onClick={() => upload(backup)}>
                      Upload
                    </Button>
                  )}
                  {data.storage && backup.remote_status === 'failed' && (
                    <Button variant="outline" size="sm" disabled={busy} onClick={() => upload(backup)}>
                      Upload again
                    </Button>
                  )}
                  {backup.status === 'success' && (
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={busy || working}
                      onClick={() => setAsking({ action: 'restore', backup })}
                    >
                      Restore
                    </Button>
                  )}
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={busy || inProgress(backup)}
                    onClick={() => setAsking({ action: 'delete', backup })}
                  >
                    Delete
                  </Button>
                </div>
              </div>
              {backup.error && (
                <p className="mt-1 whitespace-pre-wrap break-words text-rose-400">
                  Failed: {backup.error}
                </p>
              )}
              {backup.remote_status === 'uploading' && (
                <p className="mt-1 text-amber-400">Uploading to the backup storage…</p>
              )}
              {backup.remote_status === 'stored' && (
                <p className="mt-1">
                  {backup.files.length > 0
                    ? 'Also in the backup storage'
                    : 'Only in the backup storage. Restoring downloads it first.'}
                </p>
              )}
              {backup.remote_error && (
                <p className="mt-1 whitespace-pre-wrap break-words text-rose-400">
                  Upload failed: {backup.remote_error}
                </p>
              )}
              {backup.restore_status === 'running' && (
                <p className="mt-1 text-amber-400">Restoring…</p>
              )}
              {backup.restore_status === 'success' && backup.restored_at && (
                <p className="mt-1 text-emerald-400">
                  Restored {formatDateTime(backup.restored_at)}
                </p>
              )}
              {backup.restore_error && (
                <p className="mt-1 whitespace-pre-wrap break-words text-rose-400">
                  Restore failed: {backup.restore_error}
                </p>
              )}
              {backup.files.length > 0 && (
                <ul className="mt-1 space-y-0.5">
                  {backup.files.map((file) => (
                    <li key={file.name}>
                      <a
                        href={`${base}/${backup.id}/files/${encodeURIComponent(file.name)}`}
                        download
                        className="break-all text-emerald-400 hover:underline"
                      >
                        {file.name}
                      </a>{' '}
                      ({formatSize(file.size)})
                    </li>
                  ))}
                </ul>
              )}
            </li>
          ))}
        </ul>
      </Card>
    </div>
  )
}
