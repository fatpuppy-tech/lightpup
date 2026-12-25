import type { Application } from './api'

/** The data that disappears when an application is deleted, one item per line. */
export function lostData(app: Application): string[] {
  const volumes = (app.volumes ?? '')
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
  return [
    ...(app.database_kind ? [`The ${app.database_kind} database and everything in it`] : []),
    ...volumes.map((volume) => `Volume ${volume}`),
    ...(app.build_type === 'docker_compose' ? ['All volumes of the Compose file'] : []),
  ]
}
