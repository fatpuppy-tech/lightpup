import { describe, expect, it } from 'vitest'
import type { Application } from './api'
import { lostData } from './lostData'

const app = (fields: Partial<Application>) => ({ build_type: 'static', ...fields }) as Application

describe('lostData', () => {
  it('names databases and volumes', () => {
    expect(lostData(app({}))).toEqual([])
    expect(lostData(app({ database_kind: 'mysql', volumes: 'a:/a\n\n b:/b ' }))).toEqual([
      'The mysql database and everything in it',
      'Volume a:/a',
      'Volume b:/b',
    ])
    expect(lostData(app({ build_type: 'docker_compose' }))).toHaveLength(1)
  })
})
