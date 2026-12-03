import { Show, SignInButton, SignUpButton, UserButton } from '@clerk/react'
import { useEffect, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { Link, NavLink, useLocation, useMatch } from 'react-router'

type IconName = 'overview' | 'agencies' | 'roles' | 'models' | 'servers' | 'agents' | 'back' | 'menu' | 'close'
function Icon({ name }: { name: IconName }) {
  const paths: Record<IconName, ReactNode> = {
    overview: <><rect x="3" y="3" width="7" height="7" rx="1.5" /><rect x="14" y="3" width="7" height="7" rx="1.5" /><rect x="3" y="14" width="7" height="7" rx="1.5" /><rect x="14" y="14" width="7" height="7" rx="1.5" /></>,
    agencies: <><path d="M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /></>,
    roles: <><circle cx="12" cy="8" r="3.25" /><path d="M5 20a7 7 0 0 1 14 0" /></>,
    models: <><path d="M12 3 4 7.5v9L12 21l8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9" /></>,
    servers: <><rect x="4" y="4" width="16" height="6" rx="2" /><rect x="4" y="14" width="16" height="6" rx="2" /><path d="M8 7h.01M8 17h.01" /></>,
    agents: <><rect x="4" y="6" width="16" height="13" rx="3" /><path d="M12 3v3M8 12h.01M16 12h.01M9 16h6" /></>,
    back: <path d="m14 6-6 6 6 6M8 12h12" />,
    menu: <path d="M4 6h16M4 12h16M4 18h16" />,
    close: <path d="M6 6l12 12M18 6 6 18" />,
  }
  return <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">{paths[name]}</svg>
}
function SidebarLink({ to, icon, children, end = false }: { to: string; icon: IconName; children: ReactNode; end?: boolean }) {
  return <NavLink to={to} end={end} className={({ isActive }) => `sidebar-link${isActive ? ' is-active' : ''}`}><Icon name={icon} /><span>{children}</span></NavLink>
}
export function Shell({ children }: { children: ReactNode }) {
  const match = useMatch('/agencies/:name/*')
  const agency = match?.params.name
  const base = agency ? `/agencies/${encodeURIComponent(agency)}` : ''
  const [open, setOpen] = useState(false)
  const menuButton = useRef<HTMLButtonElement>(null)
  const closeButton = useRef<HTMLButtonElement>(null)
  const closeNavigation = () => { setOpen(false); menuButton.current?.focus() }
  const location = useLocation()
  useEffect(() => { setOpen(false) }, [location.pathname])
  useEffect(() => {
    if (!open) return
    closeButton.current?.focus()
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') { setOpen(false); menuButton.current?.focus() } }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [open])
  return <div className="app-layout">
    {open && <button className="sidebar-backdrop" aria-label="Close navigation" onClick={closeNavigation} />}
    <aside className={`app-sidebar${open ? ' sidebar-open' : ''}`} id="primary-sidebar">
      <div className="sidebar-brand"><Link to="/" className="brand"><span className="brand-mark" aria-hidden="true">AP</span><span>Agent Platform</span></Link><button ref={closeButton} className="sidebar-close" onClick={closeNavigation} aria-label="Close navigation"><Icon name="close" /></button></div>
      <Show when="signed-in"><nav className="sidebar-nav" aria-label="Main navigation">
        <p className="sidebar-heading">Workspace</p>
        <SidebarLink to="/" icon="overview" end>Overview</SidebarLink>
        <SidebarLink to="/agencies" icon="agencies" end>Agencies</SidebarLink>
        {agency && <div className="agency-navigation">
          <div className="agency-nav-heading"><span>Agency</span><Link to="/agencies" aria-label="All agencies"><Icon name="back" /></Link></div>
          <p className="sidebar-agency" title={agency}>{agency}</p>
          <SidebarLink to={base} icon="overview" end>Overview</SidebarLink>
          <SidebarLink to={`${base}/agent-namespaces`} icon="agents">Agent namespaces</SidebarLink>
          <SidebarLink to={`${base}/roles`} icon="roles">Agent roles</SidebarLink>
          <SidebarLink to={`${base}/llms`} icon="models">LLMs</SidebarLink>
          <SidebarLink to={`${base}/mcp-servers`} icon="servers">MCP servers</SidebarLink>
        </div>}
      </nav></Show>
      <div className="sidebar-footer"><span className="status-dot" /> <span>Agent Platform</span></div>
    </aside>
    <div className="app-content">
      <header className="app-topbar"><div className="topbar-context"><button ref={menuButton} type="button" className="sidebar-menu" onClick={() => setOpen(true)} aria-expanded={open} aria-controls="primary-sidebar" aria-label="Open navigation"><Icon name="menu" /></button><span>{agency ? 'Agency workspace' : 'Workspace'}</span></div><div className="topbar-actions"><Show when="signed-in"><UserButton /></Show><Show when="signed-out"><SignInButton mode="modal"><button className="auth-link">Sign in</button></SignInButton><SignUpButton mode="modal"><button className="auth-button">Sign up</button></SignUpButton></Show></div></header>
      <main className="app-main">{children}</main>
    </div>
  </div>
}
