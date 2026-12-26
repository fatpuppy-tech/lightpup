import { describe, expect, it } from 'vitest'
import { onlyWorksOnServer, previewLink } from './previewLink'

describe('previewLink', () => {
  it('uses the port of the page, except for HTTPS', () => {
    expect(previewLink('a.test', { protocol: 'http:', port: '3000' })).toBe('http://a.test:3000')
    expect(previewLink('a.test', { protocol: 'http:', port: '' })).toBe('http://a.test')
    expect(previewLink('a.test', { protocol: 'https:', port: '8443' })).toBe('http://a.test')
  })

  it('knows which addresses other computers cannot open', () => {
    expect(onlyWorksOnServer('x.preview.localhost', 'paas.example.com')).toBe(true)
    expect(onlyWorksOnServer('x.preview.localhost', 'localhost')).toBe(false)
    expect(onlyWorksOnServer('x.preview.example.com', 'paas.example.com')).toBe(false)
  })
})
