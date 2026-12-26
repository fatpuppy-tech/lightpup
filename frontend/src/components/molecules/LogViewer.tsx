import { useEffect, useRef } from 'react'
import { Button } from '../atoms/Button'

type LogViewerProps = {
  title: string
  text: string
  /** Name of the downloaded file. */
  filename: string
}

/** Log output with copy and download. Stays at the end while new lines arrive. */
export function LogViewer({ title, text, filename }: LogViewerProps) {
  const ref = useRef<HTMLPreElement>(null)
  const atEnd = useRef(true)

  useEffect(() => {
    if (ref.current && atEnd.current) ref.current.scrollTop = ref.current.scrollHeight
  }, [text])

  function download() {
    const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }))
    const a = document.createElement('a')
    a.href = url
    a.download = filename
    a.click()
    URL.revokeObjectURL(url)
  }

  return (
    <div>
      <div className="mb-2 flex items-center justify-between gap-2">
        <h3 className="text-sm font-semibold text-zinc-100">{title}</h3>
        <div className="flex gap-2">
          <Button variant="outline" size="sm" onClick={() => navigator.clipboard.writeText(text)}>
            Copy
          </Button>
          <Button variant="outline" size="sm" onClick={download}>
            Download
          </Button>
        </div>
      </div>
      <pre
        ref={ref}
        onScroll={(e) => {
          const { scrollHeight, scrollTop, clientHeight } = e.currentTarget
          atEnd.current = scrollHeight - scrollTop - clientHeight < 20
        }}
        className="max-h-[28rem] overflow-auto whitespace-pre-wrap rounded-md bg-black p-3 text-xs text-zinc-300"
      >
        {text || 'No output yet.'}
      </pre>
    </div>
  )
}
