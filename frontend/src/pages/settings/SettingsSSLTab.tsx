import { useEffect, useState, type FormEvent } from 'react'
import { Button } from '../../components/atoms/Button'
import { Card } from '../../components/atoms/Card'
import { Input } from '../../components/atoms/Input'
import { Textarea } from '../../components/atoms/Textarea'
import { ConfirmModal } from '../../components/molecules/ConfirmModal'
import { FormField } from '../../components/molecules/FormField'
import { useToast } from '../../contexts/ToastContext'
import { api, type CertificateInfo, type Certificates } from '../../lib/api'

const EMPTY = { domain: '', cert_pem: '', key_pem: '' }

function describe(c: CertificateInfo): string {
  if (!c.expires_at) return c.error ? 'No certificate' : 'Waiting for a certificate'
  const date = new Date(c.expires_at)
  const verb = date < new Date() ? 'Expired' : 'Expires'
  return `${verb} ${date.toLocaleDateString()} · ${c.automatic ? 'renewed automatically' : 'uploaded'}`
}

export function SettingsSSLTab() {
  const { toast } = useToast()
  const [data, setData] = useState<Certificates | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [upload, setUpload] = useState(EMPTY)
  const [deleting, setDeleting] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    api<Certificates>('/api/ssl/list')
      .then(setData)
      .catch((e) => setError(e instanceof Error ? e.message : 'Failed to load certificates.'))
  }, [])

  /** Every change answers with the new list. */
  async function change(path: string, init: RequestInit, message: string): Promise<boolean> {
    setBusy(true)
    try {
      setData(await api<Certificates>(path, init))
      toast(message, 'success')
      return true
    } catch (e) {
      toast(e instanceof Error ? e.message : 'Something went wrong', 'error')
      return false
    } finally {
      setBusy(false)
    }
  }

  const post = (body: unknown) => ({ method: 'POST', body: JSON.stringify(body) })

  async function handleUpload(e: FormEvent) {
    e.preventDefault()
    const domain = upload.domain.trim()
    const ok = await change(
      '/api/ssl/upload',
      post({ ...upload, domain }),
      `Certificate uploaded for ${domain}.`
    )
    if (ok) setUpload(EMPTY)
  }

  async function handleDelete() {
    if (!deleting) return
    const path = `/api/ssl/delete/${encodeURIComponent(deleting)}`
    await change(path, { method: 'DELETE' }, `Certificate for ${deleting} removed.`)
    setDeleting(null)
  }

  return (
    <div className="space-y-6 pt-4">
      {data && !data.https && (
        <Card className="border-amber-900/60">
          <h3 className="text-sm font-semibold text-amber-300">HTTPS is off</h3>
          <p className="mt-1 text-xs text-zinc-400">
            Set <code>LIGHTPUP_HTTPS_PORT=443</code> and <code>LIGHTPUP_PORT=80</code>, then restart
            LightPup. If a proxy in front of LightPup already handles HTTPS, leave this off.
          </p>
        </Card>
      )}

      <Card>
        <h3 className="text-sm font-semibold text-zinc-100">Certificates</h3>
        <p className="mt-1 text-xs text-zinc-500">
          With HTTPS on, LightPup gets and renews free certificates from Let&apos;s Encrypt for the
          dashboard and every application domain. The domain must point to this server, and port 80
          must be reachable from the internet.
        </p>
        {error ? (
          <p className="mt-4 text-xs text-red-400">{error}</p>
        ) : !data ? (
          <p className="mt-4 text-xs text-zinc-500">Loading…</p>
        ) : data.certificates.length === 0 ? (
          <p className="mt-4 text-xs text-zinc-500">
            No certificates yet. Give an application a public domain, or upload a certificate below.
          </p>
        ) : (
          <ul className="mt-4 space-y-2">
            {data.certificates.map((c) => (
              <li
                key={c.domain}
                className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-zinc-800 bg-zinc-900/60 px-3 py-2"
              >
                <div className="min-w-0 flex-1">
                  <p className="font-mono text-sm text-zinc-200">{c.domain}</p>
                  <p className="text-xs text-zinc-500">{describe(c)}</p>
                  {c.error && (
                    <p className="mt-1 break-words text-xs text-red-400">Last attempt: {c.error}</p>
                  )}
                </div>
                {data.https && (c.error || !c.expires_at) && (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={busy}
                    onClick={() =>
                      change(
                        '/api/ssl/provision',
                        post({ domain: c.domain }),
                        `Got a certificate for ${c.domain}.`
                      )
                    }
                  >
                    {busy ? 'Working…' : 'Try now'}
                  </Button>
                )}
                {c.expires_at && (
                  <Button variant="ghost" size="sm" onClick={() => setDeleting(c.domain)}>
                    Remove
                  </Button>
                )}
              </li>
            ))}
          </ul>
        )}
      </Card>

      <Card>
        <h3 className="text-sm font-semibold text-zinc-100">Upload a certificate</h3>
        <p className="mt-1 text-xs text-zinc-500">
          Used instead of an automatic one. You have to replace it yourself before it expires.
        </p>
        <form onSubmit={handleUpload} className="mt-4 space-y-4">
          <FormField label="Domain">
            <Input
              required
              value={upload.domain}
              onChange={(e) => setUpload({ ...upload, domain: e.target.value })}
              placeholder="app.example.com"
              className="w-full"
            />
          </FormField>
          <FormField label="Certificate (PEM)" hint="Including intermediate certificates">
            <Textarea
              required
              rows={4}
              value={upload.cert_pem}
              onChange={(e) => setUpload({ ...upload, cert_pem: e.target.value })}
              placeholder="-----BEGIN CERTIFICATE-----"
            />
          </FormField>
          <FormField label="Private key (PEM)">
            <Textarea
              required
              rows={4}
              value={upload.key_pem}
              onChange={(e) => setUpload({ ...upload, key_pem: e.target.value })}
              placeholder="-----BEGIN PRIVATE KEY-----"
            />
          </FormField>
          <Button type="submit" disabled={busy}>
            Upload
          </Button>
        </form>
      </Card>

      <ConfirmModal
        open={deleting !== null}
        title="Remove certificate"
        message={
          <>
            Remove the certificate for <span className="font-mono">{deleting}</span>? If HTTPS is on
            and an application uses this domain, LightPup requests a new one.
          </>
        }
        confirmLabel="Remove"
        onConfirm={handleDelete}
        onCancel={() => setDeleting(null)}
        variant="danger"
        loading={busy}
      />
    </div>
  )
}
