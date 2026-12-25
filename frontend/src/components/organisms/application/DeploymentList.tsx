import { useState } from 'react'
import { useToast } from '../../../contexts/ToastContext'
import type { Application, Deployment } from '../../../lib/api'
import { api, formatDateTime, statusToBadgeVariant } from '../../../lib/api'
import { Badge } from '../../atoms/Badge'
import { Button } from '../../atoms/Button'
import { Card } from '../../atoms/Card'
import { LogViewer } from '../../molecules/LogViewer'

type DeploymentListProps = {
  app: Application
  deployments: Deployment[]
  editable: boolean
  /** Called after an earlier version went live. */
  onReleased: () => Promise<void>
}

export function DeploymentList({ app, deployments, editable, onReleased }: DeploymentListProps) {
  const { toast } = useToast()
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [releasingId, setReleasingId] = useState<string | null>(null)
  // The list is polled while a deployment runs, so its log grows on screen.
  const selected = deployments.find((d) => d.id === selectedId)

  async function release(deployment: Deployment) {
    setReleasingId(deployment.id)
    try {
      await api(`/api/applications/${app.id}/release`, {
        method: 'POST',
        body: JSON.stringify({ deployment_id: deployment.id }),
      })
      await onReleased()
      toast(`${deployment.version} is live again.`, 'success')
    } catch (err) {
      toast(err instanceof Error ? err.message : 'Release failed', 'error')
    } finally {
      setReleasingId(null)
    }
  }

  return (
    <section className="space-y-4">
      <Card className="p-4">
        <h2 className="mb-3 text-sm font-semibold text-zinc-100">Deployments</h2>
        {deployments.length === 0 && <p className="text-sm text-zinc-500">No deployments yet.</p>}
        <div className="space-y-2">
          {deployments.map((d) => {
            const live = app.live_deployment_id === d.id
            return (
              <div
                key={d.id}
                className={`flex flex-wrap items-center justify-between gap-2 rounded-md border bg-zinc-900/60 px-4 py-3 ${
                  d.id === selectedId ? 'border-emerald-500/50' : 'border-zinc-800'
                }`}
              >
                <button
                  type="button"
                  className="min-w-0 flex-1 cursor-pointer text-left hover:opacity-90"
                  onClick={() => setSelectedId(d.id === selectedId ? null : d.id)}
                >
                  <div className="text-sm font-medium text-zinc-100">
                    {d.version}
                    {live && <span className="ml-2 text-[10px] text-emerald-400">(live)</span>}
                  </div>
                  <div className="mt-1 text-xs text-zinc-500">
                    {formatDateTime(d.started_at)}
                    {d.finished_at && ` • Finished ${formatDateTime(d.finished_at)}`}
                  </div>
                </button>
                <Badge variant={statusToBadgeVariant(d.status)}>{d.status}</Badge>
                {d.status === 'success' && !live && app.build_type !== 'docker_compose' && (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={releasingId !== null || !editable}
                    onClick={() => release(d)}
                  >
                    {releasingId === d.id ? 'Releasing…' : 'Release'}
                  </Button>
                )}
              </div>
            )
          })}
        </div>
      </Card>
      {selected && (
        <Card className="p-4">
          <LogViewer
            title={`Log of ${selected.version}`}
            text={selected.logs ?? ''}
            filename={`deployment-${selected.id}.txt`}
          />
        </Card>
      )}
    </section>
  )
}
