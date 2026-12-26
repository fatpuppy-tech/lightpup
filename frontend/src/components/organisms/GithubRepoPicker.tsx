import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { api } from '../../lib/api'
import { Input } from '../atoms/Input'
import { FormField } from '../molecules/FormField'

type GithubRepo = {
  id: number
  full_name: string
  html_url: string
  private: boolean
  default_branch: string
}

type GithubRepoPickerProps = {
  repoUrl: string
  branch: string
  onChange: (repoUrl: string, branch: string) => void
}

/** Pick a repository of the connected GitHub account, or enter any Git URL. */
export function GithubRepoPicker({ repoUrl, branch, onChange }: GithubRepoPickerProps) {
  const [connected, setConnected] = useState<boolean | null>(null)
  const [repos, setRepos] = useState<GithubRepo[]>([])
  const [search, setSearch] = useState('')
  const [webhook, setWebhook] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    ;(async () => {
      try {
        const settings = await api<{ connected: boolean }>('/api/settings/github')
        if (cancelled) return
        setConnected(settings.connected)
        if (!settings.connected) return
        const result = await api<{ repos: GithubRepo[] }>('/api/github/repos')
        if (!cancelled) setRepos(result.repos)
      } catch {
        // Entering a URL still works.
        if (!cancelled) setConnected((current) => current ?? false)
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])

  async function select(repo: GithubRepo) {
    onChange(repo.html_url, repo.default_branch)
    setSearch('')
    setWebhook('Setting up deploy on push…')
    try {
      await api(`/api/github/repos/${repo.full_name}/webhook`, { method: 'POST' })
      setWebhook('Pushes to this branch will deploy automatically.')
    } catch (err) {
      const reason = err instanceof Error ? err.message : 'unknown error'
      setWebhook(`Deploy on push could not be set up (${reason}). You can still deploy by hand.`)
    }
  }

  const matches = repos.filter((r) => r.full_name.toLowerCase().includes(search.toLowerCase()))

  return (
    <div className="space-y-3">
      {connected === false && (
        <p className="text-xs text-zinc-500">
          Public repositories work right away.{' '}
          <Link to="/settings/integrations" className="text-emerald-400 hover:underline">
            Connect GitHub
          </Link>{' '}
          for private ones and to deploy on push.
        </p>
      )}
      {repos.length > 0 && (
        <FormField label="Search your repositories">
          <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder="my-app" />
        </FormField>
      )}
      {search && (
        <div className="max-h-48 overflow-y-auto rounded-md border border-zinc-700 bg-zinc-900">
          {matches.length === 0 && (
            <div className="p-3 text-center text-sm text-zinc-500">No repositories found</div>
          )}
          {matches.map((repo) => (
            <button
              key={repo.id}
              type="button"
              onClick={() => select(repo)}
              className="w-full cursor-pointer border-b border-zinc-800 p-3 text-left last:border-0 hover:bg-zinc-800"
            >
              <div className="font-medium text-zinc-100">{repo.full_name}</div>
              <div className="text-xs text-zinc-500">
                {repo.private ? 'Private' : 'Public'} · {repo.default_branch}
              </div>
            </button>
          ))}
        </div>
      )}
      <div className="grid gap-4 md:grid-cols-[2fr_1fr]">
        <FormField label="Repository">
          <Input
            value={repoUrl}
            onChange={(e) => onChange(e.target.value, branch)}
            placeholder="https://github.com/owner/repo"
          />
        </FormField>
        <FormField label="Branch">
          <Input
            value={branch}
            onChange={(e) => onChange(repoUrl, e.target.value)}
            placeholder="main"
          />
        </FormField>
      </div>
      {webhook && <p className="text-xs text-zinc-500">{webhook}</p>}
    </div>
  )
}
