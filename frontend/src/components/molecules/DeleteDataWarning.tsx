type DeleteDataWarningProps = {
  /** What is deleted, e.g. "the application" */
  what: string
  /** Everything that is lost with it */
  lost: string[]
}

export function DeleteDataWarning({ what, lost }: DeleteDataWarningProps) {
  return (
    <>
      <p className="font-semibold text-rose-400">
        This permanently deletes {what} and all data, including its backups. It cannot be undone.
        Download a backup first if you may need the data.
      </p>
      <ul className="mt-2 max-h-60 list-disc space-y-1 overflow-y-auto pl-5">
        {lost.map((item) => (
          <li key={item} className="break-all">
            {item}
          </li>
        ))}
      </ul>
    </>
  )
}
