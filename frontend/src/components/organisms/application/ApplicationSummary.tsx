import type { ReactNode } from 'react'
import type { Application, Deployment } from '../../../lib/api'
import { appStatusToBadgeVariant, formatDateTime, statusToBadgeVariant } from '../../../lib/api'
import { Badge } from '../../atoms/Badge'
import { Card } from '../../atoms/Card'

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div>
      <div className="font-semibold text-zinc-300">{label}</div>
      <div className="mt-1 break-all">{children}</div>
    </div>
  )
}

const SOURCE_LABELS: Record<Application['build_type'], string> = {
  static: 'Docker image',
  docker: 'Dockerfile',
  docker_compose: 'Docker Compose',
  railpack: 'Railpack',
}

type ApplicationSummaryProps = { app: Application; latest: Deployment | null }

export function ApplicationSummary({ app, latest }: ApplicationSummaryProps) {
  return (
    <section className="space-y-4">
      <Card className="p-4">
        <div className="flex items-center justify-between">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">{app.name}</h2>
            {app.domain && (
              <a
                href={`http://${app.domain}`}
                target="_blank"
                rel="noreferrer"
                className="mt-1 block text-xs text-emerald-400 hover:underline"
              >
                {app.domain}
              </a>
            )}
          </div>
          <Badge variant={appStatusToBadgeVariant(app.status)}>{app.status}</Badge>
        </div>
        <div className="mt-4 grid gap-4 text-xs text-zinc-400 md:grid-cols-3">
          <Fact label="Source">
            {SOURCE_LABELS[app.build_type]}
            {app.build_type === 'static' && <div className="mt-1 text-zinc-500">{app.image}</div>}
            {app.repo_url && (
              <div className="mt-1 text-zinc-500">
                {app.repo_url} ({app.repo_branch || 'main'})
              </div>
            )}
          </Fact>
          <Fact label="Port">
            {app.port}
            {app.build_type !== 'docker_compose' && (
              <div className="mt-1 text-zinc-500">
                On the host: {app.live_slot === 'secondary' ? app.port_staging : app.port_primary}
              </div>
            )}
          </Fact>
          {app.database_kind && <Fact label="Database">{app.database_kind}</Fact>}
          {app.volumes && (
            <Fact label="Volumes">
              <span className="whitespace-pre-line">{app.volumes}</span>
            </Fact>
          )}
        </div>
      </Card>

      <Card className="p-4">
        <h3 className="mb-2 text-xs font-semibold uppercase tracking-wide text-zinc-400">
          Latest deployment
        </h3>
        {latest ? (
          <div className="flex items-center justify-between text-xs">
            <div>
              <div className="text-sm font-medium text-zinc-100">{latest.version}</div>
              <div className="mt-1 text-zinc-500">
                {formatDateTime(latest.started_at)}
                {latest.finished_at && ` • Finished ${formatDateTime(latest.finished_at)}`}
              </div>
            </div>
            <Badge variant={statusToBadgeVariant(latest.status)}>{latest.status}</Badge>
          </div>
        ) : (
          <p className="text-xs text-zinc-500">
            No deployments yet. Use the Deploy button to start one.
          </p>
        )}
      </Card>
    </section>
  )
}
