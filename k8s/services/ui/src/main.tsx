import { ClerkProvider, Show, SignInButton, useAuth } from '@clerk/react'
import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter, Link, Route, Routes } from 'react-router'
import { AgentNamespaceDetails, ProjectDetails, ProjectSection, Projects } from './projects'
import { Breadcrumbs } from './breadcrumbs'
import { Shell } from './shell'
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
      <p className="text-sm font-semibold uppercase tracking-widest text-[#95e8b4]">Workspace</p>
      <h1 id="overview-title" className="mt-2 text-3xl font-semibold tracking-tight">Platform overview</h1>
      <p className="mt-3 max-w-2xl text-[#c0cbd8]">Manage projects and agents from your workspace.</p>
      <div className="overview-grid">
        <Link to="/projects" className="overview-card"><span className="overview-card-icon" aria-hidden="true">▦</span><strong>Projects</strong><span>Open a project to manage its agents, roles, and LLMs.</span><span className="overview-card-action">View projects →</span></Link>
        <div className="overview-card"><span className="overview-card-icon" aria-hidden="true">◉</span><strong>API status</strong><span role="status" aria-live="polite">{status}</span></div>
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
    <Shell>
      {!isLoaded ? <p role="status">Loading authentication…</p> : <>
        <Show when="signed-in"><Routes>
          <Route path="/" element={<Overview />} />
          <Route path="/projects" element={<Projects />} />
          <Route path="/projects/:name" element={<ProjectDetails />} />
          <Route path="/projects/:name/roles" element={<ProjectSection section="roles" />} />
          <Route path="/projects/:name/llms" element={<ProjectSection section="llms" />} />
          <Route path="/projects/:name/agent-namespaces" element={<ProjectSection section="agent-namespaces" />} />
          <Route path="/projects/:name/agent-namespaces/:agentNamespace" element={<AgentNamespaceDetails />} />
          <Route path="*" element={<NotFound />} />
        </Routes></Show>
        <Show when="signed-out"><section><h1 className="text-3xl font-semibold">Sign in to Agent Platform</h1><p className="mt-3 text-slate-300">Use your account to access the administration application.</p><SignInButton mode="modal"><button className="auth-button mt-6">Sign in</button></SignInButton></section></Show>
      </>}
    </Shell>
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
