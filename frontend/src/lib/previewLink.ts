type Page = Pick<Location, 'protocol' | 'port'>

/**
 * Address of a preview or application, on the ports this page was opened with. Always starts with
 * HTTP: LightPup redirects to HTTPS as soon as there is a certificate.
 */
export function previewLink(host: string, page: Page = window.location): string {
  const port = page.protocol === 'http:' && page.port ? `:${page.port}` : ''
  return `http://${host}${port}`
}

/** `*.localhost` always means the computer the browser runs on. */
export function onlyWorksOnServer(host: string, pageHost = window.location.hostname): boolean {
  const local = (name: string) =>
    name === 'localhost' || name.endsWith('.localhost') || name === '127.0.0.1'
  return local(host) && !local(pageHost)
}
