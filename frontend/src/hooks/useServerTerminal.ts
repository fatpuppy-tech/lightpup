import { useEffect, useState, type RefObject } from 'react'
import { Terminal } from 'xterm'
import { FitAddon } from 'xterm-addon-fit'
import 'xterm/css/xterm.css'
import { terminalTheme } from '../lib/terminalTheme'

/**
 * Runs a shell on `serverId` inside `containerRef` while `serverId` is set.
 * The terminal follows the size of its container. Returns true once connected.
 */
export function useServerTerminal(
  containerRef: RefObject<HTMLDivElement | null>,
  serverId: string | null
): boolean {
  const [connectedTo, setConnectedTo] = useState<string | null>(null)

  useEffect(() => {
    const container = containerRef.current
    if (!serverId || !container) return

    const term = new Terminal({
      fontFamily:
        'JetBrains Mono, ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, "Liberation Mono", "Courier New", monospace',
      fontSize: 13,
      theme: { ...terminalTheme },
      cursorBlink: true,
      scrollback: 2000,
    })
    const fitAddon = new FitAddon()
    term.loadAddon(fitAddon)
    term.open(container)
    fitAddon.fit()

    const proto = window.location.protocol === 'https:' ? 'wss' : 'ws'
    const socket = new WebSocket(
      `${proto}://${window.location.host}/api/servers/${encodeURIComponent(serverId)}/terminal/ws`
    )
    socket.binaryType = 'arraybuffer'

    const fit = () => {
      fitAddon.fit()
      if (socket.readyState === WebSocket.OPEN && term.rows > 0 && term.cols > 0) {
        socket.send(JSON.stringify({ type: 'resize', rows: term.rows, cols: term.cols }))
      }
    }

    let disposed = false
    socket.addEventListener('open', () => {
      if (disposed) return
      setConnectedTo(serverId)
      term.focus()
      fit()
    })
    socket.addEventListener('message', (event) => {
      if (disposed) return
      // Shell output is binary, because a chunk may end inside a UTF-8 character.
      term.write(typeof event.data === 'string' ? event.data : new Uint8Array(event.data))
    })
    socket.addEventListener('close', () => {
      if (disposed) return
      // Also reveals the terminal when the connection was refused, so the message is visible.
      setConnectedTo(serverId)
      term.write('\r\n\x1b[31m[disconnected]\x1b[0m\r\n')
    })
    const onData = term.onData((data) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(data)
    })

    const resizeObserver = new ResizeObserver(fit)
    resizeObserver.observe(container)

    return () => {
      disposed = true
      setConnectedTo(null)
      resizeObserver.disconnect()
      onData.dispose()
      socket.close()
      term.dispose()
    }
  }, [containerRef, serverId])

  return serverId !== null && connectedTo === serverId
}
