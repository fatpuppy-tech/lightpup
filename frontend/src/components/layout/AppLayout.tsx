import { lazy, Suspense, useState } from 'react'
import { Outlet } from 'react-router-dom'
import { TerminalBar } from '../TerminalBar'
import { TerminalOverlayProvider, useTerminalOverlay } from '../../contexts/TerminalOverlayContext'
import { AppHeader } from '../molecules/AppHeader'
import { MobileMenu } from '../organisms/MobileMenu'
import { Sidebar } from '../organisms/Sidebar'

// The terminal emulator is large, so it is loaded when first opened.
const TerminalOverlay = lazy(() =>
  import('../TerminalOverlay').then((m) => ({ default: m.TerminalOverlay }))
)

function TerminalPanel() {
  const { isOpen } = useTerminalOverlay()
  return isOpen ? (
    <Suspense>
      <TerminalOverlay />
    </Suspense>
  ) : null
}

export function AppLayout() {
  const [menuOpen, setMenuOpen] = useState(false)
  const closeMenu = () => setMenuOpen(false)
  const toggleMenu = () => setMenuOpen((prev) => !prev)

  return (
    <TerminalOverlayProvider>
      <div className="flex h-screen flex-col overflow-hidden bg-zinc-950 text-zinc-100 md:flex-row">
        <AppHeader onMenuClick={toggleMenu} isMenuOpen={menuOpen} />
        <Sidebar />
        <MobileMenu isOpen={menuOpen} onClose={closeMenu} />
        <main className="min-h-0 min-w-0 flex-1 overflow-auto pb-14">
          <Outlet />
        </main>
      </div>
      <TerminalBar />
      <TerminalPanel />
    </TerminalOverlayProvider>
  )
}
