import { useNavigate, useParams } from 'react-router-dom'
import { PageHeaderBack } from '../components/molecules/PageHeader'
import { ApplicationForm } from '../components/organisms/ApplicationForm'
import { PageMain } from '../components/layout/PageMain'
import type { Application } from '../lib/api'
import { api } from '../lib/api'

export function NewApplicationPage() {
  const { projectId } = useParams()
  const navigate = useNavigate()

  if (!projectId) return null

  return (
    <div className="flex-1 min-h-screen bg-zinc-950 flex flex-col">
      <header className="flex items-center justify-between border-b border-zinc-800 px-8 py-6">
        <PageHeaderBack onBack={() => navigate(-1)} trail="New application" />
      </header>
      <PageMain>
        <div className="rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
          <h2 className="mb-4 text-sm font-semibold text-zinc-100">
            New Application
          </h2>
          <ApplicationForm
            onSubmit={async (payload) => {
              const app = await api<Application>(`/api/projects/${projectId}/applications`, {
                method: 'POST',
                body: JSON.stringify(payload),
              })
              navigate(`/applications/${app.id}`, { replace: true })
            }}
          />
        </div>
      </PageMain>
    </div>
  )
}

