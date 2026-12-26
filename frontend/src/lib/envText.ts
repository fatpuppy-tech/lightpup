import type { EnvVarItem } from './api'

/** Parse `KEY=value` lines. Blank lines and `#` comments are skipped; matching quotes are removed. */
export function parseEnvText(text: string): Record<string, string> {
  const env: Record<string, string> = {}
  for (const raw of text.split('\n')) {
    const line = raw.trim()
    if (!line || line.startsWith('#')) continue
    const eq = line.indexOf('=')
    if (eq < 1) throw new Error(`Not a KEY=value line: ${line}`)
    const key = line.slice(0, eq).trim().replace(/^export\s+/, '')
    const value = line.slice(eq + 1).trim()
    const quoted = value.match(/^(["'])(.*)\1$/)
    env[key] = quoted ? quoted[2] : value
  }
  return env
}

export function formatEnvText(env: Record<string, string>): string {
  return Object.entries(env)
    .map(([key, value]) => `${key}=${value}`)
    .join('\n')
}

/** Insert or replace a variable, keeping the list sorted by key. */
export function withEnvVar(vars: EnvVarItem[], added: EnvVarItem): EnvVarItem[] {
  return [...vars.filter((v) => v.key !== added.key), added].sort((a, b) =>
    a.key.localeCompare(b.key)
  )
}
