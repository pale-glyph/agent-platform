import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter, Link, NavLink, Route, Routes } from 'react-router'
import './style.css'

function Overview() {
  const [status, setStatus] = useState('Checking API…')

  useEffect(() => {
    const controller = new AbortController()
    fetch('/api/health/ready', { signal: controller.signal })
      .then((response) => {
        if (!response.ok) throw new Error('API unavailable')
        return response.json()
      })
      .then((body: { status?: string }) => setStatus(body.status === 'ok' ? 'API is ready' : 'API returned an unexpected response'))
      .catch(() => { if (!controller.signal.aborted) setStatus('API is unavailable') })
    return () => controller.abort()
  }, [])

  return (
    <section aria-labelledby="overview-title">
      <p className="text-sm font-semibold uppercase tracking-widest text-indigo-700">Kubernetes</p>
      <h1 id="overview-title" className="mt-2 text-3xl font-semibold tracking-tight text-slate-950">Platform overview</h1>
      <p className="mt-3 max-w-2xl text-slate-600">The Kubernetes administration application is being built. Connect to the API to check the service is ready.</p>
      <div className="mt-8 rounded-xl border border-slate-200 bg-white p-6 shadow-sm">
        <h2 className="font-semibold text-slate-900">API status</h2>
        <p role="status" aria-live="polite" className="mt-2 text-sm text-slate-600">{status}</p>
      </div>
    </section>
  )
}

function NotFound() {
  return <section><h1 className="text-3xl font-semibold">Page not found</h1><Link className="mt-4 inline-block text-indigo-700 underline" to="/">Return to overview</Link></section>
}

function App() {
  return (
    <div className="min-h-screen bg-slate-50 text-slate-900">
      <header className="border-b border-slate-200 bg-white">
        <div className="mx-auto flex max-w-6xl items-center justify-between px-6 py-5">
          <Link to="/" className="font-bold tracking-tight">Agent Platform</Link>
          <nav aria-label="Main navigation"><NavLink to="/" end className="rounded px-3 py-2 text-sm font-medium text-indigo-700 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-indigo-700">Overview</NavLink></nav>
        </div>
      </header>
      <main className="mx-auto max-w-6xl px-6 py-12"><Routes><Route path="/" element={<Overview />} /><Route path="*" element={<NotFound />} /></Routes></main>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(<BrowserRouter><App /></BrowserRouter>)
