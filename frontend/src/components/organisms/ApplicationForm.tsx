import { useEffect, useState } from 'react'
import type { Application, ApplicationPayload, Server } from '../../lib/api'
import { useAuth } from '../../contexts/AuthContext'
import { api, isAdmin } from '../../lib/api'
import type { AppPreset } from '../../lib/appPresets'
import { formatEnvText, parseEnvText } from '../../lib/envText'
import { PRESET_DEFAULTS, presetEnv } from '../../lib/presetDefaults'
import { Button } from '../atoms/Button'
import { Input } from '../atoms/Input'
import { Textarea } from '../atoms/Textarea'
import { AppPresetSelector } from '../molecules/AppPresetSelector'
import { FormField } from '../molecules/FormField'
import { OptionCard } from '../molecules/OptionCard'
import { GithubRepoPicker } from './GithubRepoPicker'

type Source = 'image' | 'repo' | 'dockerfile' | 'compose'

const SOURCES: { key: Source; title: string; description: string }[] = [
  { key: 'image', title: 'Docker image', description: 'From the app library or any registry' },
  { key: 'repo', title: 'Git repository', description: 'Build and deploy your code' },
  { key: 'dockerfile', title: 'Dockerfile', description: 'Paste one, without other files' },
  { key: 'compose', title: 'Docker Compose', description: 'Several containers together' },
]

const SELECT_CLASS =
  'w-full rounded-md border border-zinc-700 bg-zinc-900 px-2 py-1.5 text-sm text-zinc-100 outline-none focus:border-emerald-500'

function sourceOf(app: Partial<Application> | undefined): Source {
  if (app?.build_type === 'docker_compose') return 'compose'
  if (app?.repo_url) return 'repo'
  return app?.dockerfile_content ? 'dockerfile' : 'image'
}

type ApplicationFormProps = {
  /** The application to edit; leave out to create one. */
  initial?: Application
  onSubmit: (payload: ApplicationPayload) => Promise<void>
  /** Disables submitting, e.g. for viewers. */
  disabled?: boolean
}

export function ApplicationForm({ initial, onSubmit, disabled }: ApplicationFormProps) {
  const admin = isAdmin(useAuth().user)
  const [source, setSource] = useState<Source>(sourceOf(initial))
  const [preset, setPreset] = useState<AppPreset | null>(null)
  const [servers, setServers] = useState<Server[]>([])
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [form, setForm] = useState({
    name: initial?.name ?? '',
    image: sourceOf(initial) === 'image' ? (initial?.image ?? '') : '',
    port: String(initial?.port ?? 80),
    domain: initial?.domain ?? '',
    repoUrl: initial?.repo_url ?? '',
    repoBranch: initial?.repo_branch ?? 'main',
    useDockerfile: initial?.build_type === 'docker',
    dockerfilePath: initial?.dockerfile_path ?? 'Dockerfile',
    dockerfile: initial?.dockerfile_content ?? '',
    compose: initial?.docker_compose_content ?? '',
    hostAccess: initial?.compose_host_access ?? false,
    serverId: initial?.server_id ?? '',
    healthPath: initial?.health_path ?? '',
    healthTimeout: String(initial?.health_timeout_secs ?? 5),
    volumes: initial?.volumes ?? '',
    env: '',
    database: '',
    databaseName: '',
  })

  function set<K extends keyof typeof form>(key: K, value: (typeof form)[K]) {
    setForm((prev) => ({ ...prev, [key]: value }))
  }

  useEffect(() => {
    api<Server[]>('/api/servers')
      .then(setServers)
      .catch(() => setServers([]))
  }, [])

  function applyPreset(next: AppPreset) {
    const defaults = PRESET_DEFAULTS[next.id]
    const previousName = preset?.name.toLowerCase()
    setPreset(next)
    setForm((prev) => ({
      ...prev,
      image: next.image,
      port: String(next.defaultPort || 80),
      // Follow the preset until the user picks a name.
      name: !prev.name || prev.name === previousName ? next.name.toLowerCase() : prev.name,
      volumes: defaults?.volumes?.join('\n') ?? '',
      env: formatEnvText(presetEnv(next.id)),
      database: defaults?.database ?? '',
    }))
  }

  function payload(): ApplicationPayload {
    const repo = source === 'repo'
    return {
      name: form.name.trim(),
      image: source === 'image' ? form.image.trim() : 'built-by-lightpup',
      port: Number(form.port),
      domain: form.domain.trim() || null,
      build_type:
        source === 'image'
          ? 'static'
          : source === 'compose'
            ? 'docker_compose'
            : source === 'repo' && !form.useDockerfile
              ? 'railpack'
              : 'docker',
      repo_url: repo ? form.repoUrl.trim() : null,
      repo_branch: repo ? form.repoBranch.trim() || 'main' : null,
      dockerfile_path: repo && form.useDockerfile ? form.dockerfilePath.trim() : null,
      dockerfile_content: source === 'dockerfile' ? form.dockerfile : null,
      docker_compose_content: source === 'compose' ? form.compose : null,
      ...(admin && { compose_host_access: source === 'compose' && form.hostAccess }),
      server_id: form.serverId || null,
      health_path: form.healthPath.trim() || null,
      health_timeout_secs: Number(form.healthTimeout) || null,
      volumes: source === 'compose' ? null : form.volumes.trim() || null,
      ...(!initial && {
        env: parseEnvText(form.env),
        db_preset_id: source === 'compose' ? null : form.database || null,
        db_name: form.databaseName.trim() || null,
      }),
    }
  }

  function missing(): string | null {
    if (source === 'image' && !form.image.trim()) return 'Pick an app or enter a Docker image'
    if (source === 'repo' && !form.repoUrl.trim()) return 'Enter a repository'
    if (source === 'dockerfile' && !form.dockerfile.trim()) return 'Paste a Dockerfile'
    if (source === 'compose' && !form.compose.trim()) return 'Paste a Compose file'
    if (!form.name.trim()) return 'Enter a name'
    return null
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    const problem = missing()
    setError(problem)
    if (problem) return
    setSaving(true)
    try {
      await onSubmit(payload())
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not save the application')
    } finally {
      setSaving(false)
    }
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-6">
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
        {SOURCES.map(({ key, ...option }) => (
          <OptionCard key={key} {...option} selected={source === key} onSelect={() => setSource(key)} />
        ))}
      </div>

      {source === 'image' && (
        <div className="space-y-4">
          {!initial && <AppPresetSelector selectedPreset={preset} onSelect={applyPreset} />}
          <FormField label="Image" hint={initial ? undefined : 'Filled in by the library; any other image works too.'}>
            <Input
              value={form.image}
              onChange={(e) => set('image', e.target.value)}
              placeholder="ghcr.io/owner/app:latest"
            />
          </FormField>
        </div>
      )}

      {source === 'repo' && (
        <div className="space-y-4">
          <GithubRepoPicker
            repoUrl={form.repoUrl}
            branch={form.repoBranch}
            onChange={(repoUrl, repoBranch) => setForm((prev) => ({ ...prev, repoUrl, repoBranch }))}
          />
          <div className="grid gap-3 sm:grid-cols-2">
            <OptionCard
              title="Detect automatically"
              description="Railpack recognises Node, Python, Go, PHP and more"
              selected={!form.useDockerfile}
              onSelect={() => set('useDockerfile', false)}
            />
            <OptionCard
              title="Dockerfile"
              description="Use the one in the repository"
              selected={form.useDockerfile}
              onSelect={() => set('useDockerfile', true)}
            />
          </div>
          {form.useDockerfile && (
            <FormField label="Dockerfile path" hint="Relative to the repository root">
              <Input
                value={form.dockerfilePath}
                onChange={(e) => set('dockerfilePath', e.target.value)}
                placeholder="Dockerfile"
              />
            </FormField>
          )}
        </div>
      )}

      {source === 'dockerfile' && (
        <FormField label="Dockerfile" hint="COPY has nothing to copy here; use a repository for that.">
          <Textarea
            rows={10}
            value={form.dockerfile}
            onChange={(e) => set('dockerfile', e.target.value)}
            placeholder={'FROM nginx:alpine\nRUN echo "Hello" > /usr/share/nginx/html/index.html'}
          />
        </FormField>
      )}

      {source === 'compose' && (
        <div className="space-y-4">
          <FormField
            label="Compose file"
            hint="Use images rather than build. Variables of the application are available as ${NAME}."
          >
            <Textarea
              rows={12}
              value={form.compose}
              onChange={(e) => set('compose', e.target.value)}
              placeholder={"services:\n  web:\n    image: nginx:alpine\n    ports:\n      - '8080:80'"}
            />
          </FormField>
          {admin ? (
            <label className="flex items-start gap-2 text-xs text-zinc-400">
              <input
                type="checkbox"
                checked={form.hostAccess}
                onChange={(e) => set('hostAccess', e.target.checked)}
                className="mt-0.5 accent-emerald-500"
              />
              <span>
                <span className="font-medium text-zinc-200">Allow access to the server</span>
                <br />
                Needed for host folders, privileged containers, the host network or the Docker
                socket. Whoever controls these containers can then control the server.
              </span>
            </label>
          ) : (
            <p className="text-xs text-zinc-500">
              {initial?.compose_host_access
                ? 'An admin allowed this file to access the server. If you change the file, an admin has to allow it again.'
                : 'Host folders, privileged containers, the host network and the Docker socket need the permission of an admin.'}
            </p>
          )}
        </div>
      )}

      <div className="grid gap-4 md:grid-cols-2">
        <FormField label="Name">
          <Input
            value={form.name}
            onChange={(e) => set('name', e.target.value)}
            placeholder="my-app"
          />
        </FormField>
        <FormField
          label="Port"
          hint={
            source === 'compose'
              ? "The host port your Compose file publishes, e.g. 8080 for '8080:80'"
              : 'The port the app listens on inside its container (also passed as PORT)'
          }
        >
          <Input
            type="number"
            min={1}
            max={65535}
            required
            value={form.port}
            onChange={(e) => set('port', e.target.value)}
          />
        </FormField>
      </div>

      <FormField label="Domain (optional)" hint="Requests for this host go to the application.">
        <Input
          value={form.domain}
          onChange={(e) => set('domain', e.target.value)}
          placeholder="app.example.com"
        />
      </FormField>

      {!initial && source !== 'compose' && (
        <div className="grid gap-4 md:grid-cols-2">
          <FormField
            label="Database"
            hint="Starts next to the app. Its settings are added as DATABASE_URL, DB_HOST, DB_USER and so on."
          >
            <select
              value={form.database}
              onChange={(e) => set('database', e.target.value)}
              className={SELECT_CLASS}
            >
              <option value="">None</option>
              <option value="postgres">PostgreSQL</option>
              <option value="mysql">MySQL</option>
              <option value="mariadb">MariaDB</option>
            </select>
          </FormField>
          {form.database && (
            <FormField label="Database name (optional)">
              <Input
                value={form.databaseName}
                onChange={(e) => set('databaseName', e.target.value)}
                placeholder={form.name || 'app'}
              />
            </FormField>
          )}
        </div>
      )}

      {!initial && (
        <FormField label="Environment variables (optional)" hint="One KEY=value per line">
          <Textarea
            rows={5}
            value={form.env}
            onChange={(e) => set('env', e.target.value)}
            placeholder="NODE_ENV=production"
          />
        </FormField>
      )}

      <details className="rounded-lg border border-zinc-800 p-4" open={!!preset && !!form.volumes}>
        <summary className="cursor-pointer text-sm font-medium text-zinc-300">Advanced</summary>
        <div className="mt-4 space-y-4">
          {source !== 'compose' && (
            <FormField
              label="Volumes"
              hint="One name:/path/in/container per line. Only data in volumes survives a deployment. Apps with volumes are briefly offline while deploying."
            >
              <Textarea
                rows={2}
                value={form.volumes}
                onChange={(e) => set('volumes', e.target.value)}
                placeholder="data:/var/lib/app"
              />
            </FormField>
          )}
          <FormField label="Server">
            <select
              value={form.serverId}
              onChange={(e) => set('serverId', e.target.value)}
              className={SELECT_CLASS}
            >
              <option value="">Default (first active server, or local Docker)</option>
              {servers.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name} ({s.address})
                </option>
              ))}
            </select>
          </FormField>
          {source !== 'compose' && (
            <div className="grid gap-4 md:grid-cols-2">
              <FormField
                label="Health check path"
                hint="A new version gets traffic only after this URL answers successfully."
              >
                <Input
                  value={form.healthPath}
                  onChange={(e) => set('healthPath', e.target.value)}
                  placeholder="/health"
                />
              </FormField>
              <FormField label="Health check timeout (seconds)">
                <Input
                  type="number"
                  min={1}
                  max={60}
                  value={form.healthTimeout}
                  onChange={(e) => set('healthTimeout', e.target.value)}
                />
              </FormField>
            </div>
          )}
        </div>
      </details>

      {error && (
        <div
          role="alert"
          className="rounded-lg border border-red-500/50 bg-red-500/10 p-3 text-sm text-red-400"
        >
          {error}
        </div>
      )}
      <div className="flex justify-end">
        <Button type="submit" disabled={saving || disabled}>
          {saving ? 'Saving…' : initial ? 'Save' : 'Create application'}
        </Button>
      </div>
    </form>
  )
}
