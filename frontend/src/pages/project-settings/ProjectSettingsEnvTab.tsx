import { useParams } from 'react-router-dom'
import { Card } from '../../components/atoms/Card'
import { EnvVarsEditor } from '../../components/organisms/EnvVarsEditor'
import { deleteProjectEnv, listProjectEnv, setProjectEnv } from '../../lib/api'

export function ProjectSettingsEnvTab() {
  const { projectId } = useParams()
  if (!projectId) return null

  return (
    <div className="space-y-6 pt-6">
      <div>
        <h2 className="text-base font-semibold text-zinc-100">Environment variables</h2>
        <p className="mt-1 max-w-xl text-sm text-zinc-500">
          Shared by every application in this project. A variable of the application itself wins over
          one with the same key here.
        </p>
      </div>
      <Card className="p-5">
        <EnvVarsEditor
          ownerId={projectId}
          list={listProjectEnv}
          save={setProjectEnv}
          remove={deleteProjectEnv}
        />
      </Card>
    </div>
  )
}
