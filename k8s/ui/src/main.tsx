import { ClerkProvider, Show, SignInButton, SignUpButton, UserButton, useAuth } from '@clerk/react'
import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter, Link, NavLink, Route, Routes } from 'react-router'
import { AgentNamespaceDetails, ProjectDetails, Projects } from './projects'
import { Breadcrumbs } from './breadcrumbs'
import './style.css'

function Overview() {
  const { getToken, userId } = useAuth()
  const [status, setStatus] = useState('Checking API…')

  useEffect(() => {
    const controller = new AbortController()
    async function checkApi() {
      try {
        const token = await getToken()
        if (!token) throw new Error('No session token')
        const response = await fetch('/api/me', {
          signal: controller.signal,
          headers: { Authorization: `Bearer ${token}` },
        })
        if (!response.ok) throw new Error('API rejected the session')
        const body: { userId?: string } = await response.json()
        if (!controller.signal.aborted) {
          setStatus(body.userId === userId ? 'API connected' : 'API returned an unexpected response')
        }
      } catch {
        if (!controller.signal.aborted) setStatus('Unable to authenticate with the API')
      }
    }
    void checkApi()
    return () => controller.abort()
  }, [getToken, userId])

  return (
    <section aria-labelledby="overview-title">
      <Breadcrumbs items={[{ label: 'Overview' }]} />
      <p className="text-sm font-semibold uppercase tracking-widest text-[#95e8b4]">Kubernetes</p>
      <h1 id="overview-title" className="mt-2 text-3xl font-semibold tracking-tight">Platform overview</h1>
      <p className="mt-3 max-w-2xl text-[#c0cbd8]">The Kubernetes administration application is being built.</p>
      <div className="mt-8 rounded-xl border border-[#334155] bg-[#1e293b] p-6 shadow-sm">
        <h2 className="font-semibold text-[#e2e8f0]">API status</h2>
        <p role="status" aria-live="polite" className="mt-2 text-sm text-[#c0cbd8]">{status}</p>
      </div>
    </section>
  )
}

function NotFound() {
  return <section><Breadcrumbs items={[{ label: 'Page not found' }]} /><h1 className="text-3xl font-semibold">Page not found</h1><Link className="mt-4 inline-block text-[#95e8b4] underline" to="/">Return to overview</Link></section>
}

function App() {
  const { isLoaded } = useAuth()
  return (
    <div className="min-h-screen bg-[#0f172a] text-[#e2e8f0]">
      <header className="border-b border-[#334155] bg-[#1e293b]">
        <div className="mx-auto flex max-w-6xl items-center justify-between gap-4 px-6 py-5">
          <Link to="/" className="brand font-bold tracking-tight"><span className="brand-mark" aria-hidden="true">AP</span>Agent Platform</Link>
          <div className="flex items-center gap-4">
            <Show when="signed-in">
              <nav aria-label="Main navigation"><NavLink to="/" end className="rounded px-3 py-2 text-sm font-medium text-[#95e8b4] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]">Overview</NavLink><NavLink to="/projects" className="rounded px-3 py-2 text-sm font-medium text-[#95e8b4] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]">Projects</NavLink></nav>
              <UserButton />
            </Show>
            <Show when="signed-out">
              <SignInButton mode="modal"><button className="rounded px-3 py-2 text-sm font-medium text-[#95e8b4] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]">Sign in</button></SignInButton>
              <SignUpButton mode="modal"><button className="rounded bg-[#95e8b4] px-3 py-2 text-sm font-medium text-[#102218] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]">Sign up</button></SignUpButton>
            </Show>
          </div>
        </div>
      </header>
      <main className="mx-auto max-w-6xl px-6 py-12">
        {!isLoaded ? <p role="status">Loading authentication…</p> : <>
          <Show when="signed-in"><Routes><Route path="/" element={<Overview />} /><Route path="/projects" element={<Projects />} /><Route path="/projects/:namespace/:name" element={<ProjectDetails />} /><Route path="/projects/:namespace/:name/agent-namespaces/:agent" element={<AgentNamespaceDetails />} /><Route path="*" element={<NotFound />} /></Routes></Show>
          <Show when="signed-out"><section><h1 className="text-3xl font-semibold">Sign in to Agent Platform</h1><p className="mt-3 text-[#c0cbd8]">Use your account to access the administration application.</p><SignInButton mode="modal"><button className="mt-6 rounded bg-[#95e8b4] px-4 py-2 font-medium text-[#102218] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]">Sign in</button></SignInButton></section></Show>
        </>}
      </main>
    </div>
  )
}

function Bootstrap() {
  const [key, setKey] = useState<string | null>(null)
  const [error, setError] = useState(false)

  useEffect(() => {
    const controller = new AbortController()
    async function loadConfig() {
      try {
        let publishableKey: unknown = import.meta.env.VITE_CLERK_PUBLISHABLE_KEY
        if (!publishableKey) {
          const response = await fetch('/config.json', { signal: controller.signal, cache: 'no-store' })
          if (!response.ok) throw new Error('Configuration unavailable')
          const config: { publishableKey?: unknown } = await response.json()
          publishableKey = config.publishableKey
        }
        if (typeof publishableKey !== 'string' || !/^pk_(test|live)_[a-zA-Z0-9_]+$/.test(publishableKey)) throw new Error('Invalid publishable key')
        if (!controller.signal.aborted) setKey(publishableKey)
      } catch {
        if (!controller.signal.aborted) setError(true)
      }
    }
    void loadConfig()
    return () => controller.abort()
  }, [])

  if (error) return <main className="p-8" role="alert">Unable to load authentication configuration. Contact your administrator.</main>
  if (!key) return <main className="p-8" role="status">Loading authentication…</main>
  return <ClerkProvider publishableKey={key}><BrowserRouter><App /></BrowserRouter></ClerkProvider>
}

createRoot(document.getElementById('root')!).render(<Bootstrap />)
