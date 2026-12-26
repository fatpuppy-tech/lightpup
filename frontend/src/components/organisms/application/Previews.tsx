import { useCallback, useEffect, useState } from 'react'
import { useToast } from '../../../contexts/ToastContext'
import type { Application, Preview } from '../../../lib/api'
import {
  api,
  deletePreviewEnv,
  formatDateTime,
  listPreviewEnv,
  setPreviewEnv,
} from '../../../lib/api'
import { githubRepoName } from '../../../lib/github'
import { onlyWorksOnServer, previewLink } from '../../../lib/previewLink'
import { Badge } from '../../atoms/Badge'
import { Button } from '../../atoms/Button'
import { Card } from '../../atoms/Card'
import { Input } from '../../atoms/Input'
import { ConfirmModal } from '../../molecules/ConfirmModal'
import { FormField } from '../../molecules/FormField'
import { LogViewer } from '../../molecules/LogViewer'
import { EnvVarsEditor } from '../EnvVarsEditor'

const BADGES = { pending: 'warning', building: 'warning', running: 'success', failed: 'danger' } as const

const inProgress = (p: Preview) => p.status === 'pending' || p.status === 'building'

type PreviewsProps = {
  app: Application
  editable: boolean
  onAppChanged: (app: Application) => void
}

/** Branches of the application's repository, each running under its own address. */
export function Previews({ app, editable, onAppChanged }: PreviewsProps) {
  const { toast } = useToast()
  const [previews, setPreviews] = useState<Preview[] | null>(null)
  const [branch, setBranch] = useState('')
  const [days, setDays] = useState('7')
  const [busy, setBusy] = useState(false)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [deleting, setDeleting] = useState<Preview | null>(null)
  const base = `/api/applications/${app.id}/previews`
  const repo = githubRepoName(app.repo_url)
  const selected = previews?.find((p) => p.id === selectedId)

  const load = useCallback(async () => setPreviews(await api<Preview[]>(base)), [base])

  useEffect(() => {
    load().catch(() => toast('Failed to load previews', 'error'))
  }, [load, toast])

  const working = previews?.some(inProgress) ?? false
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
      setDeleting(null)
    }
  }

  function create(e: React.FormEvent) {
    e.preventDefault()
    void run(async () => {
      const preview = await api<Preview>(base, {
        method: 'POST',
        body: JSON.stringify({ branch, expires_in_days: days ? Number(days) : null }),
      })
      setSelectedId(preview.id)
      setBranch('')
    }, 'Building the preview.')
  }

  async function togglePullRequests(enabled: boolean) {
    setBusy(true)
    try {
      onAppChanged(
        await api<Application>(`/api/applications/${app.id}`, {
          method: 'PUT',
          body: JSON.stringify({ preview_pull_requests: enabled }),
        })
      )
      if (enabled) {
        // Webhooks from earlier versions only report pushes.
        await api(`/api/github/repos/${repo}/webhook`, { method: 'POST' }).catch((err) => {
          const reason = err instanceof Error ? err.message : 'unknown error'
          throw new Error(
            `Turned on, but the webhook could not be set up (${reason}). Add it by hand, with the events Pushes and Pull requests.`
          )
        })
      }
      toast(enabled ? 'New pull requests get a preview.' : 'Pull requests no longer get previews.', 'success')
    } catch (err) {
      toast(err instanceof Error ? err.message : 'Something went wrong', 'error')
    } finally {
      setBusy(false)
    }
  }

  if (!previews) return <p className="text-sm text-zinc-500">Loading previews…</p>

  return (
    <div className="space-y-4">
      <ConfirmModal
        open={deleting !== null}
        title="Delete preview"
        message={`The preview of ${deleting?.branch} and its data are deleted. The branch itself stays.`}
        confirmLabel="Delete preview"
        variant="danger"
        onConfirm={() =>
          deleting && run(() => api(`${base}/${deleting.id}`, { method: 'DELETE' }), 'Preview deleted.')
        }
        onCancel={() => setDeleting(null)}
        loading={busy}
      />

      <Card className="p-4">
        <h2 className="mb-1 text-sm font-semibold text-zinc-100">Previews</h2>
        <p className="mb-4 text-xs text-zinc-500">
          Run another branch next to the application, under its own public address. Previews start
          without data: volumes are not copied
          {app.database_kind && ', and each one gets its own empty database'}. Pushing to the branch
          updates its preview, if the repository has a webhook.
        </p>
        {editable && (
          <form className="mb-4 flex flex-wrap items-end gap-3" onSubmit={create}>
            <FormField label="Branch">
              <Input
                value={branch}
                onChange={(e) => setBranch(e.target.value)}
                placeholder="feature/login"
                autoComplete="off"
                fullWidth={false}
                className="w-56 font-mono"
              />
            </FormField>
            <FormField label="Delete after">
              <select
                value={days}
                onChange={(e) => setDays(e.target.value)}
                className="block rounded-md border border-zinc-700 bg-zinc-900 px-2 py-1.5 text-sm text-zinc-100 outline-none focus:border-emerald-500"
              >
                <option value="1">1 day</option>
                <option value="7">7 days</option>
                <option value="30">30 days</option>
                <option value="">Never</option>
              </select>
            </FormField>
            <Button type="submit" size="sm" disabled={busy || !branch.trim()}>
              Create preview
            </Button>
          </form>
        )}
        {previews.some((p) => onlyWorksOnServer(p.url)) && (
          <p className="mb-3 text-xs text-amber-400">
            These addresses only open on the server itself. To make previews public, set
            LIGHTPUP_PREVIEW_DOMAIN and create them again.
          </p>
        )}
        {previews.length === 0 && <p className="text-sm text-zinc-500">No previews yet.</p>}
        <ul className="space-y-2">
          {previews.map((p) => (
            <li
              key={p.id}
              className={`flex flex-wrap items-center justify-between gap-2 rounded-md border bg-zinc-900/60 px-3 py-2 ${
                p.id === selectedId ? 'border-emerald-500/50' : 'border-zinc-800'
              }`}
            >
              <div className="min-w-0 text-xs text-zinc-500">
                <span className="font-mono text-sm font-medium text-zinc-100">{p.branch}</span>
                {p.pull_request && repo && (
                  <a
                    href={`https://github.com/${repo}/pull/${p.pull_request}`}
                    target="_blank"
                    rel="noreferrer"
                    className="ml-2 text-emerald-400 hover:underline"
                  >
                    #{p.pull_request}
                  </a>
                )}
                <div className="mt-0.5 break-all">
                  {p.host_port ? (
                    <a
                      href={previewLink(p.url)}
                      target="_blank"
                      rel="noreferrer"
                      className="text-emerald-400 hover:underline"
                    >
                      {p.url}
                    </a>
                  ) : (
                    p.url
                  )}
                </div>
                <div className="mt-0.5">
                  {p.expires_at ? `Until ${formatDateTime(p.expires_at)}` : 'Until you delete it'}
                  {p.status === 'failed' && p.host_port && ' • The previous build is still running'}
                </div>
              </div>
              <div className="flex items-center gap-2">
                <Badge variant={BADGES[p.status]}>{p.status}</Badge>
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => setSelectedId(p.id === selectedId ? null : p.id)}
                >
                  {p.id === selectedId ? 'Hide log' : 'Log'}
                </Button>
                {editable && (
                  <>
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={busy || inProgress(p)}
                      onClick={() =>
                        run(() => api(`${base}/${p.id}/rebuild`, { method: 'POST' }), 'Building again.')
                      }
                    >
                      Rebuild
                    </Button>
                    <Button variant="outline" size="sm" disabled={busy} onClick={() => setDeleting(p)}>
                      Delete
                    </Button>
                  </>
                )}
              </div>
            </li>
          ))}
        </ul>
      </Card>

      {selected && (
        <Card className="p-4">
          <LogViewer
            title={`Build of ${selected.branch}`}
            text={selected.logs ?? ''}
            filename={`preview-${selected.id}.txt`}
          />
        </Card>
      )}

      {editable && repo && (
        <Card className="p-4">
          <label className="flex items-start gap-2 text-xs text-zinc-500">
            <input
              type="checkbox"
              checked={app.preview_pull_requests}
              disabled={busy}
              onChange={(e) => void togglePullRequests(e.target.checked)}
              className="mt-0.5 accent-emerald-500"
            />
            <span>
              <span className="font-medium text-zinc-200">Preview pull requests</span>
              <span className="mt-1 block">
                Every new pull request on GitHub gets a preview, which is deleted when the pull request
                is closed. Pull requests from forks are ignored, because their code could read your
                variables.
              </span>
            </span>
          </label>
        </Card>
      )}

      {editable && (
        <Card className="p-4">
          <h2 className="mb-1 text-sm font-semibold text-zinc-100">Preview variables</h2>
          <p className="mb-4 text-xs text-zinc-500">
            Previews get the application&apos;s variables. Values set here replace them, for example the
            address of an external database or a payment key that previews must not use. They apply from
            the next build.
          </p>
          <EnvVarsEditor
            ownerId={app.id}
            list={listPreviewEnv}
            save={setPreviewEnv}
            remove={deletePreviewEnv}
          />
        </Card>
      )}
    </div>
  )
}
