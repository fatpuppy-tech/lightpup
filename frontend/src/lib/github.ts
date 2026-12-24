/** Display label and link for a GitHub repository URL (HTTPS or SSH form), or null if it isn't one. */
export function githubRepoFromUrl(
  repoUrl?: string | null
): { label: string; href: string } | null {
  const match = repoUrl
    ?.trim()
    .match(/^(?:https?:\/\/(?:[^@/]+@)?(?:www\.)?github\.com\/|git@github\.com:)([^/\s]+)\/([^/\s]+)/i)
  if (!match) return null
  const label = `${match[1]}/${match[2].replace(/\.git$/i, '')}`
  return { label, href: `https://github.com/${label}` }
}
