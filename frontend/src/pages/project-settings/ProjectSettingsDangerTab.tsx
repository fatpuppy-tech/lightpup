import { useState } from 'react'
import { useNavigate, useParams } from 'react-router-dom'
import { Button } from '../../components/atoms/Button'
import { Card } from '../../components/atoms/Card'
import { ConfirmModal } from '../../components/molecules/ConfirmModal'
import { DeleteDataWarning } from '../../components/molecules/DeleteDataWarning'
import { useToast } from '../../contexts/ToastContext'
import { api, type Application, type Project } from '../../lib/api'
import { lostData } from '../../lib/lostData'

export function ProjectSettingsDangerTab() {
  const { projectId = '' } = useParams()
  const navigate = useNavigate()
  const { toast } = useToast()
  const [project, setProject] = useState<Project | null>(null)
  const [apps, setApps] = useState<Application[]>([])
  const [confirming, setConfirming] = useState(false)
  const [busy, setBusy] = useState(false)

  const fail = (err: unknown) =>
    toast(err instanceof Error ? err.message : 'Something went wrong', 'error')

  /** Load right before asking, so the warning lists what exists now. */
  async function ask() {
    setBusy(true)
    try {
      const [nextProject, nextApps] = await Promise.all([
        api<Project>(`/api/projects/${projectId}`),
        api<Application[]>(`/api/projects/${projectId}/applications`),
      ])
      setProject(nextProject)
      setApps(nextApps)
      setConfirming(true)
    } catch (err) {
      fail(err)
    } finally {
      setBusy(false)
    }
  }

  async function remove() {
    setBusy(true)
    try {
      await api(`/api/projects/${projectId}`, { method: 'DELETE' })
      toast('Project deleted.', 'success')
      navigate('/projects')
    } catch (err) {
      fail(err)
      setBusy(false)
    }
  }

  const lost = [
    ...apps.flatMap((app) => [
      `Application ${app.name}`,
      ...lostData(app).map((item) => `${app.name}: ${item}`),
    ]),
    'Members and environment variables of the project',
  ]

  return (
    <div className="space-y-6 pt-6">
      <ConfirmModal
        open={confirming}
        title="Delete project"
        message={<DeleteDataWarning what="the project with all its applications" lost={lost} />}
        confirmText={project?.name}
        confirmLabel="Delete project and data"
        variant="danger"
        onConfirm={remove}
        onCancel={() => setConfirming(false)}
        loading={busy}
      />
      <Card className="flex items-center justify-between gap-4 border-rose-900/60 p-5">
        <div>
          <h2 className="text-sm font-semibold text-zinc-100">Delete this project</h2>
          <p className="mt-1 text-xs text-zinc-500">
            Deletes every application in it with all data, including volumes and databases. This
            cannot be undone.
          </p>
        </div>
        <Button variant="danger" size="sm" onClick={ask} disabled={busy}>
          Delete project
        </Button>
      </Card>
    </div>
  )
}
