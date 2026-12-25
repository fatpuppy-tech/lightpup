import { useEffect, useState } from 'react'
import { useToast } from '../../contexts/ToastContext'
import type { EnvVarItem } from '../../lib/api'
import { withEnvVar } from '../../lib/envText'
import { Button } from '../atoms/Button'
import { Input } from '../atoms/Input'
import { FormField } from '../molecules/FormField'

type EnvVarsEditorProps = {
  /** These must not change between renders: pass module functions and an id. */
  ownerId: string
  list: (ownerId: string) => Promise<EnvVarItem[]>
  save: (ownerId: string, key: string, value: string) => Promise<EnvVarItem>
  remove: (ownerId: string, key: string) => Promise<void>
}

/** Environment variables of a project or an application. */
export function EnvVarsEditor({ ownerId, list, save, remove }: EnvVarsEditorProps) {
  const { toast } = useToast()
  const [vars, setVars] = useState<EnvVarItem[] | null>(null)
  const [key, setKey] = useState('')
  const [value, setValue] = useState('')
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    let cancelled = false
    list(ownerId)
      .then((items) => !cancelled && setVars(items))
      .catch(() => !cancelled && toast('Failed to load environment variables', 'error'))
    return () => {
      cancelled = true
    }
  }, [ownerId, list, toast])

  async function run(action: () => Promise<void>, done: string) {
    setBusy(true)
    try {
      await action()
      toast(done, 'success')
    } catch (err) {
      toast(err instanceof Error ? err.message : 'Something went wrong', 'error')
    } finally {
      setBusy(false)
    }
  }

  function handleSave(e: React.FormEvent) {
    e.preventDefault()
    void run(async () => {
      const added = await save(ownerId, key, value)
      setVars((prev) => withEnvVar(prev ?? [], added))
      setKey('')
      setValue('')
    }, 'Variable saved. It applies from the next deployment.')
  }

  return (
    <div>
      <form className="mb-4 flex flex-wrap items-end gap-3" onSubmit={handleSave}>
        <FormField label="Key">
          <Input
            value={key}
            onChange={(e) => setKey(e.target.value)}
            placeholder="e.g. API_URL"
            autoComplete="off"
            fullWidth={false}
            className="w-44 font-mono"
          />
        </FormField>
        <div className="min-w-52 flex-1">
          <FormField label="Value">
            <Input
              value={value}
              onChange={(e) => setValue(e.target.value)}
              placeholder="e.g. https://api.example.com"
              autoComplete="off"
              className="font-mono"
            />
          </FormField>
        </div>
        <Button type="submit" size="sm" disabled={!key.trim() || busy}>
          Save
        </Button>
      </form>
      {vars === null ? (
        <p className="text-sm text-zinc-500">Loading…</p>
      ) : vars.length === 0 ? (
        <p className="text-sm text-zinc-500">No variables yet.</p>
      ) : (
        <ul className="space-y-2">
          {vars.map((item) => (
            <li
              key={item.key}
              className="flex items-center justify-between gap-2 rounded-md border border-zinc-800 bg-zinc-900/60 px-3 py-2"
            >
              <button
                type="button"
                title="Edit"
                onClick={() => {
                  setKey(item.key)
                  setValue(item.value)
                }}
                className="min-w-0 cursor-pointer truncate text-left font-mono"
              >
                <span className="text-sm font-medium text-zinc-100">{item.key}</span>
                <span className="ml-2 text-xs text-zinc-500">{item.value}</span>
              </button>
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    await remove(ownerId, item.key)
                    setVars((prev) => (prev ?? []).filter((v) => v.key !== item.key))
                  }, 'Variable removed. It applies from the next deployment.')
                }
              >
                Remove
              </Button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
