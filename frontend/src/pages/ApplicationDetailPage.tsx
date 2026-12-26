import { useCallback, useEffect, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { Button } from '../components/atoms/Button'
import { Card } from '../components/atoms/Card'
import { PageMain } from '../components/layout/PageMain'
import { Breadcrumbs } from '../components/molecules/Breadcrumbs'
import { ConfirmModal } from '../components/molecules/ConfirmModal'
import { Tabs } from '../components/molecules/Tabs'
import { ApplicationForm } from '../components/organisms/ApplicationForm'
import { EnvVarsEditor } from '../components/organisms/EnvVarsEditor'
import { ApplicationLogs } from '../components/organisms/application/ApplicationLogs'
import { ApplicationSummary } from '../components/organisms/application/ApplicationSummary'
import { DeleteDataWarning } from '../components/molecules/DeleteDataWarning'
import { Backups } from '../components/organisms/application/Backups'
import { CronJobs } from '../components/organisms/application/CronJobs'
import { DeploymentList } from '../components/organisms/application/DeploymentList'
import { Previews } from '../components/organisms/application/Previews'
import { useAuth } from '../contexts/AuthContext'
import { useToast } from '../contexts/ToastContext'
import type { Application, Deployment, Project } from '../lib/api'
import {
  api,
  canEdit,
  deleteApplicationEnv,
  listApplicationEnv,
  setApplicationEnv,
} from '../lib/api'
import { lostData } from '../lib/lostData'

const TABS = [
  { key: 'summary', label: 'Summary' },
  { key: 'deployments', label: 'Deployments' },
  { key: 'previews', label: 'Previews', repositoryOnly: true },
  { key: 'logs', label: 'Logs' },
  { key: 'settings', label: 'Settings', editorsOnly: true },
  { key: 'backups', label: 'Backups', editorsOnly: true },
  { key: 'cron', label: 'Cron jobs', editorsOnly: true },
]

export function ApplicationDetailPage() {
  const { appId = '' } = useParams()
  const navigate = useNavigate()
  const [searchParams, setSearchParams] = useSearchParams()
  const { user } = useAuth()
  const { toast } = useToast()
  const editable = canEdit(user)
  const [app, setApp] = useState<Application | null>(null)
  const [project, setProject] = useState<Project | null>(null)
  const [deployments, setDeployments] = useState<Deployment[]>([])
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)

  const fromRepository = Boolean(app?.repo_url) && app?.build_type !== 'docker_compose'
  const tabs = TABS.filter(
    (t) => (editable || !t.editorsOnly) && (fromRepository || !t.repositoryOnly)
  )
  const tab = tabs.find((t) => t.key === searchParams.get('tab'))?.key ?? 'summary'
  const switchTab = (key: string) => setSearchParams({ tab: key })

  const load = useCallback(async () => {
    const [nextApp, nextDeployments] = await Promise.all([
      api<Application>(`/api/applications/${appId}`),
      api<Deployment[]>(`/api/applications/${appId}/deployments`),
    ])
    setApp(nextApp)
    setDeployments(nextDeployments)
    return nextApp
  }, [appId])

  const loadAll = useCallback(async () => {
    setError(null)
    try {
      const loaded = await load()
      setProject(await api<Project>(`/api/projects/${loaded.project_id}`))
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load application.')
    }
  }, [load])

  useEffect(() => {
    void loadAll()
  }, [loadAll])

  const deploying = deployments.some((d) => d.status === 'pending' || d.status === 'running')
  useEffect(() => {
    if (!deploying) return
    const interval = setInterval(() => void load().catch(() => {}), 2000)
    return () => clearInterval(interval)
  }, [deploying, load])

  async function run(action: () => Promise<void>) {
    setBusy(true)
    try {
      await action()
    } catch (err) {
      toast(err instanceof Error ? err.message : 'Something went wrong', 'error')
    } finally {
      setBusy(false)
    }
  }

  const deploy = () =>
    run(async () => {
      await api(`/api/applications/${appId}/deploy`, {
        method: 'POST',
        body: JSON.stringify({ version: 'latest' }),
      })
      await load()
      switchTab('deployments')
      toast('Deployment started.', 'success')
    })

  const startOrStop = (action: 'start' | 'stop') =>
    run(async () => {
      setApp(await api<Application>(`/api/applications/${appId}/${action}`, { method: 'POST' }))
      toast(action === 'start' ? 'Application started.' : 'Application stopped.', 'success')
    })

  const remove = () =>
    run(async () => {
      await api(`/api/applications/${appId}`, { method: 'DELETE' })
      toast('Application deleted.', 'success')
      navigate(app ? `/projects/${app.project_id}` : '/projects')
    })

  const canStartStop = app?.live_deployment_id && app.build_type !== 'docker_compose'

  return (
    <div className="flex min-h-screen flex-1 flex-col bg-zinc-950">
      <ConfirmModal
        open={confirmDelete}
        title="Delete application"
        message={
          app && (
            <DeleteDataWarning
              what="the application"
              lost={[...lostData(app), 'Deployments, settings and environment variables']}
            />
          )
        }
        confirmText={app?.name}
        confirmLabel="Delete application and data"
        variant="danger"
        onConfirm={remove}
        onCancel={() => setConfirmDelete(false)}
        loading={busy}
      />
      <header className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800 px-4 py-4 sm:px-6 md:px-8">
        <Breadcrumbs
          items={[
            { label: 'Projects', href: '/projects' },
            ...(project ? [{ label: project.name, href: `/projects/${project.id}` }] : []),
            { label: app?.name ?? 'Application' },
          ]}
        />
        {app && editable && (
          <div className="flex gap-2">
            {canStartStop && (
              <Button
                variant="outline"
                disabled={busy || deploying}
                onClick={() => startOrStop(app.status === 'stopped' ? 'start' : 'stop')}
              >
                {app.status === 'stopped' ? 'Start' : 'Stop'}
              </Button>
            )}
            <Button onClick={deploy} disabled={busy || deploying}>
              {deploying ? 'Deploying…' : 'Deploy'}
            </Button>
          </div>
        )}
      </header>

      <PageMain className="max-w-6xl space-y-4">
        {error ? (
          <div className="space-y-3 py-10 text-center">
            <p className="text-sm text-red-400">{error}</p>
            <Button variant="outline" size="sm" onClick={loadAll}>
              Retry
            </Button>
          </div>
        ) : !app ? (
          <div className="py-10 text-sm text-zinc-500">Loading application…</div>
        ) : (
          <>
            <Tabs
              variant="buttons"
              tabs={tabs}
              activeKey={tab}
              onTabChange={switchTab}
              aria-label="Application tabs"
            />
            {tab === 'summary' && <ApplicationSummary app={app} latest={deployments[0] ?? null} />}
            {tab === 'deployments' && (
              <DeploymentList
                app={app}
                deployments={deployments}
                editable={editable}
                onReleased={async () => void (await load())}
              />
            )}
            {tab === 'previews' && <Previews app={app} editable={editable} onAppChanged={setApp} />}
            {tab === 'logs' && <ApplicationLogs appId={app.id} />}
            {tab === 'backups' && <Backups appId={app.id} appName={app.name} />}
            {tab === 'cron' && <CronJobs appId={app.id} />}
            {tab === 'settings' && (
              <section className="space-y-6">
                <Card className="p-4">
                  <h2 className="mb-4 text-sm font-semibold text-zinc-100">Application settings</h2>
                  <ApplicationForm
                    key={app.id}
                    initial={app}
                    onSubmit={async (payload) => {
                      const updated = await api<Application>(`/api/applications/${app.id}`, {
                        method: 'PUT',
                        body: JSON.stringify(payload),
                      })
                      setApp(updated)
                      toast('Saved. Changes apply from the next deployment.', 'success')
                    }}
                  />
                </Card>
                <Card className="p-4">
                  <h2 className="mb-1 text-sm font-semibold text-zinc-100">Environment variables</h2>
                  <p className="mb-4 text-xs text-zinc-500">
                    These win over project variables with the same key.
                  </p>
                  <EnvVarsEditor
                    ownerId={app.id}
                    list={listApplicationEnv}
                    save={setApplicationEnv}
                    remove={deleteApplicationEnv}
                  />
                </Card>
                <Card className="flex items-center justify-between gap-4 border-rose-900/60 p-4">
                  <p className="text-xs text-zinc-500">
                    Delete this application and all its data, including volumes and database. This cannot be undone.
                  </p>
                  <Button variant="danger" size="sm" onClick={() => setConfirmDelete(true)}>
                    Delete application
                  </Button>
                </Card>
              </section>
            )}
          </>
        )}
      </PageMain>
    </div>
  )
}
