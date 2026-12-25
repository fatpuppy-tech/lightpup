import type { Application } from '../../../lib/api'

/** Says exactly which data is lost when an application is deleted. */
export function DeleteDataWarning({ app }: { app: Application }) {
  const volumes = (app.volumes ?? '')
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
  const lost = [
    ...(app.database_kind ? [`The ${app.database_kind} database and everything in it`] : []),
    ...volumes.map((volume) => `Volume ${volume}`),
    ...(app.build_type === 'docker_compose' ? ['All volumes of the Compose file'] : []),
    'Deployments, settings and environment variables',
  ]
  return (
    <>
      <p className="font-semibold text-rose-400">
        This permanently deletes the application and its data. It cannot be undone, and LightPup has
        no backup.
      </p>
      <ul className="mt-2 list-disc space-y-1 pl-5">
        {lost.map((item) => (
          <li key={item} className="break-all">
            {item}
          </li>
        ))}
      </ul>
    </>
  )
}
