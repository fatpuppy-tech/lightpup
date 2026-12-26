import { describe, expect, it } from 'vitest'
import { githubRepoFromUrl, githubRepoName } from './github'

describe('githubRepoFromUrl', () => {
  it.each([
    'https://github.com/org/app',
    'https://github.com/org/app.git',
    'https://github.com/org/app/tree/main',
    'git@github.com:org/app.git',
  ])('parses %s', (url) => {
    expect(githubRepoFromUrl(url)).toEqual({
      label: 'org/app',
      href: 'https://github.com/org/app',
    })
  })

  it.each([null, '', 'https://gitlab.com/org/app', 'https://github.com/org', 'https://evilgithub.com/a/b'])(
    'ignores %s',
    (url) => expect(githubRepoFromUrl(url)).toBeNull()
  )
})

describe('githubRepoName', () => {
  it.each(['org/app', 'github.com/org/app', 'https://github.com/org/app.git', 'git@github.com:org/app.git'])(
    'finds the name in %s',
    (repo) => expect(githubRepoName(repo)).toBe('org/app')
  )

  it.each([null, '', '/srv/app', './app', 'https://gitlab.com/org/app', 'github.com/org'])('ignores %s', (repo) =>
    expect(githubRepoName(repo)).toBeNull()
  )
})
