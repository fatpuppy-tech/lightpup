import { useEffect, useState } from 'react'
import { Button } from '../../components/atoms/Button'
import { Card } from '../../components/atoms/Card'
import { Input } from '../../components/atoms/Input'
import { ConfirmModal } from '../../components/molecules/ConfirmModal'
import { FormField } from '../../components/molecules/FormField'
import { useToast } from '../../contexts/ToastContext'
import type { BackupStorage } from '../../lib/api'
import { api } from '../../lib/api'

const PATH = '/api/settings/backup-storage'

/** S3-compatible storage where backups are copied to. */
export function SettingsBackupStorageTab() {
  const { toast } = useToast()
  const [form, setForm] = useState<BackupStorage | null>(null)
  const [secret, setSecret] = useState('')
  const [busy, setBusy] = useState(false)
  const [confirmOff, setConfirmOff] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    api<BackupStorage>(PATH)
      .then(setForm)
      .catch(() => toast('Failed to load the backup storage', 'error'))
  }, [toast])

  async function run(init: RequestInit, done: string) {
    setBusy(true)
    setError(null)
    try {
      setForm(await api<BackupStorage>(PATH, init))
      setSecret('')
      toast(done, 'success')
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Something went wrong')
    } finally {
      setBusy(false)
      setConfirmOff(false)
    }
  }

  function save(e: React.FormEvent) {
    e.preventDefault()
    if (!form) return
    const { endpoint, region, bucket, prefix, access_key } = form
    const body = { endpoint, region, bucket, prefix, access_key, secret_key: secret || undefined }
    void run({ method: 'PUT', body: JSON.stringify(body) }, 'The storage works and is saved.')
  }

  if (!form) return <p className="pt-4 text-sm text-zinc-500">Loading backup storage…</p>

  const text = (key: 'endpoint' | 'region' | 'bucket' | 'prefix' | 'access_key') => ({
    value: form[key],
    onChange: (e: React.ChangeEvent<HTMLInputElement>) =>
      setForm({ ...form, [key]: e.target.value }),
  })

  return (
    <div className="pt-4">
      <ConfirmModal
        open={confirmOff}
        title="Turn off backup storage"
        message="New backups stay on this server only. Copies that are in the storage already are kept there, but LightPup can no longer restore or delete them."
        confirmLabel="Turn off"
        variant="danger"
        onConfirm={() => run({ method: 'DELETE' }, 'Backup storage is off.')}
        onCancel={() => setConfirmOff(false)}
        loading={busy}
      />
      <Card className="max-w-2xl p-4">
        <h2 className="mb-1 text-sm font-semibold text-zinc-100">
          Backup storage {form.configured && <span className="text-emerald-400">(on)</span>}
        </h2>
        <p className="mb-4 text-xs text-zinc-500">
          Copies every backup, and LightPup&apos;s own database once a day, to a bucket of any
          S3-compatible service, so that they survive losing this server. The copies are not
          encrypted and contain passwords: keep the bucket private.
        </p>
        <form className="space-y-4" onSubmit={save}>
          <FormField label="Endpoint">
            <Input required type="url" placeholder="https://s3.eu-central-1.amazonaws.com" {...text('endpoint')} />
          </FormField>
          <div className="grid gap-4 sm:grid-cols-2">
            <FormField label="Bucket" hint="It must exist already">
              <Input required {...text('bucket')} />
            </FormField>
            <FormField label="Region" hint="Many services accept anything">
              <Input placeholder="us-east-1" {...text('region')} />
            </FormField>
          </div>
          <FormField label="Folder (optional)" hint="Needed if several LightPup servers use one bucket">
            <Input {...text('prefix')} />
          </FormField>
          <div className="grid gap-4 sm:grid-cols-2">
            <FormField label="Access key">
              <Input required autoComplete="off" {...text('access_key')} />
            </FormField>
            <FormField label="Secret key">
              <Input
                type="password"
                autoComplete="new-password"
                required={!form.configured}
                placeholder={form.configured ? 'Saved. Enter a new one to replace it' : ''}
                value={secret}
                onChange={(e) => setSecret(e.target.value)}
              />
            </FormField>
          </div>
          {error && <p className="break-words text-sm text-rose-400">{error}</p>}
          <div className="flex justify-end gap-2">
            {form.configured && (
              <Button variant="outline" disabled={busy} onClick={() => setConfirmOff(true)}>
                Turn off
              </Button>
            )}
            <Button type="submit" disabled={busy}>
              {busy ? 'Checking…' : 'Check and save'}
            </Button>
          </div>
        </form>
      </Card>
    </div>
  )
}
