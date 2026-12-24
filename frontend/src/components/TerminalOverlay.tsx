import { useCallback, useRef } from 'react'
import { useTerminalOverlay } from '../contexts/TerminalOverlayContext'
import { useServerTerminal } from '../hooks/useServerTerminal'

export function TerminalOverlay() {
  const {
    serverId,
    serverName,
    connectionLabel,
    closeTerminal,
    isOpen,
    terminalHeight,
    setTerminalHeight,
  } = useTerminalOverlay()
  const containerRef = useRef<HTMLDivElement>(null)
  const connected = useServerTerminal(containerRef, isOpen ? serverId : null)
  const dragRef = useRef<{ startY: number; startHeight: number } | null>(null)

  const onResizeMouseDown = useCallback(
    (e: React.MouseEvent) => {
      if (e.button !== 0) return
      e.preventDefault()
      dragRef.current = { startY: e.clientY, startHeight: terminalHeight }
      const onMouseMove = (e: MouseEvent) => {
        if (!dragRef.current) return
        const delta = dragRef.current.startY - e.clientY
        setTerminalHeight(dragRef.current.startHeight + delta)
      }
      const onMouseUp = () => {
        dragRef.current = null
        document.removeEventListener('mousemove', onMouseMove)
        document.removeEventListener('mouseup', onMouseUp)
        document.body.style.removeProperty('user-select')
        document.body.style.removeProperty('cursor')
      }
      document.body.style.userSelect = 'none'
      document.body.style.cursor = 'ns-resize'
      document.addEventListener('mousemove', onMouseMove)
      document.addEventListener('mouseup', onMouseUp)
    },
    [terminalHeight, setTerminalHeight],
  )

  if (!isOpen || !serverId) return null

  return (
    <div
      className="fixed bottom-0 left-0 right-0 z-50 flex flex-col border-t border-zinc-800 bg-zinc-900 shadow-[0_-4px_24px_rgba(0,0,0,0.4)]"
      role="region"
      aria-label="Terminal overlay"
    >
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-zinc-800 bg-zinc-900 px-4 py-2">
        <div className="flex items-center gap-2">
          <span className="text-xs font-semibold text-zinc-200">
            Terminal — {serverName ?? serverId}
          </span>
          {connectionLabel && (
            <span className="text-[11px] text-zinc-500 font-normal">
              {connectionLabel}
            </span>
          )}
        </div>
        <button
          type="button"
          onClick={closeTerminal}
          className="rounded p-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 focus:outline-none focus:ring-2 focus:ring-emerald-500"
          aria-label="Close terminal"
        >
          <svg
            className="h-4 w-4"
            fill="none"
            stroke="currentColor"
            viewBox="0 0 24 24"
            aria-hidden
          >
            <path
              strokeLinecap="round"
              strokeLinejoin="round"
              strokeWidth={2}
              d="M6 18L18 6M6 6l12 12"
            />
          </svg>
        </button>
      </div>
      <button
        type="button"
        onMouseDown={onResizeMouseDown}
        className="flex w-full cursor-ns-resize items-center justify-center border-b border-zinc-800 bg-zinc-900/80 py-1 text-zinc-500 hover:bg-zinc-800/80 hover:text-zinc-400 focus:outline-none"
        aria-label="Resize terminal"
      >
        <span className="inline-block h-1 w-8 shrink-0 rounded-full bg-current" />
      </button>
      <div
        className="terminal-container relative overflow-hidden p-2"
        style={{ height: Number.isFinite(terminalHeight) ? terminalHeight : 320 }}
      >
        <div ref={containerRef} className="h-full w-full rounded-md" />
        {!connected && (
          <div className="absolute inset-0 flex items-center justify-center bg-zinc-900/90">
            <span className="text-sm text-zinc-500">Connecting…</span>
          </div>
        )}
      </div>
    </div>
  )
}
