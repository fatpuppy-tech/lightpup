import { describe, expect, it } from 'vitest'
import { APP_PRESETS } from './appPresets'
import { formatEnvText, parseEnvText } from './envText'
import { PRESET_DEFAULTS, presetEnv } from './presetDefaults'

describe('parseEnvText', () => {
  it('reads .env style lines', () => {
    const text = '# comment\nA=1\n\nexport URL=http://x/?a=b\nQUOTED="a b"\nEMPTY='
    expect(parseEnvText(text)).toEqual({ A: '1', URL: 'http://x/?a=b', QUOTED: 'a b', EMPTY: '' })
  })

  it('rejects lines without a key', () => {
    expect(() => parseEnvText('oops')).toThrow('oops')
    expect(() => parseEnvText('=x')).toThrow()
  })

  it('round-trips', () => {
    const env = { A: '1', B: '${DB_HOST}' }
    expect(parseEnvText(formatEnvText(env))).toEqual(env)
  })
})

describe('app library', () => {
  it('has unique ids and valid image names', () => {
    expect(new Set(APP_PRESETS.map((p) => p.id)).size).toBe(APP_PRESETS.length)
    const image = /^([a-z0-9.-]+\/)*[a-z0-9._-]+:[\w.-]+$/
    expect(APP_PRESETS.filter((p) => !image.test(p.image)).map((p) => p.image)).toEqual([])
  })
})

describe('preset defaults', () => {
  it('belong to existing presets', () => {
    const ids = new Set(APP_PRESETS.map((p) => p.id))
    expect(Object.keys(PRESET_DEFAULTS).filter((id) => !ids.has(id))).toEqual([])
  })

  it('generate a new secret every time', () => {
    const [a, b] = [presetEnv('postgres'), presetEnv('postgres')]
    expect(a.POSTGRES_PASSWORD).toMatch(/^\w{24}$/)
    expect(a.POSTGRES_PASSWORD).not.toBe(b.POSTGRES_PASSWORD)
    expect(presetEnv('ghost').database__connection__host).toBe('${DB_HOST}')
  })
})
