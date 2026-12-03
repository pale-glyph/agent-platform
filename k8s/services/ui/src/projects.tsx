import { useAuth } from '@clerk/react'
import { useEffect, useState } from 'react'
import { Link, useParams } from 'react-router'
import { Breadcrumbs } from './breadcrumbs'

type Project = { name: string; displayName: string; createdAt: string | null }
type LoadState<T> = { kind: 'loading' } | { kind: 'error'; message: string } | { kind: 'ready'; value: T }

function useApi<T>(path: string): LoadState<T> {
  const { getToken, userId } = useAuth()
  const [state, setState] = useState<LoadState<T>>({ kind: 'loading' })
  useEffect(() => {
    const controller = new AbortController()
    setState({ kind: 'loading' })
    async function load() {
      try {
        const token = await getToken()
        if (!token) throw new Error('Please sign in again.')
        const response = await fetch(path, { signal: controller.signal, headers: { Authorization: `Bearer ${token}` } })
        if (response.status === 404) throw new Error('Project not found.')
        if (response.status === 401) throw new Error('Your session could not be verified. Please sign in again.')
        if (!response.ok) throw new Error('The requested data is unavailable. Please try again later.')
        const value: T = await response.json()
        if (!controller.signal.aborted) setState({ kind: 'ready', value })
      } catch (error) {
        if (!controller.signal.aborted) setState({ kind: 'error', message: error instanceof Error ? error.message : 'Projects are unavailable.' })
      }
    }
    void load()
    return () => controller.abort()
  }, [path, getToken, userId])
  return state
}

export function Projects() {
  const state = useApi<{ items: Project[] }>('/api/projects')
  return <section aria-labelledby="projects-title">
    <Breadcrumbs items={[{ label: 'Projects' }]} />
    <p className="text-sm font-semibold uppercase tracking-widest text-[#95e8b4]">Workspace</p>
    <h1 id="projects-title" className="mt-2 text-3xl font-semibold tracking-tight">Projects</h1>
    <p className="mt-3 text-[#c0cbd8]">Projects available in your workspace.</p>
    {state.kind === 'loading' && <p className="mt-8" role="status">Loading projects…</p>}
    {state.kind === 'error' && <p className="mt-8 text-[#ffb9c6]" role="alert">{state.message}</p>}
    {state.kind === 'ready' && (state.value.items.length === 0
      ? <p className="mt-8 rounded-xl border border-[#334155] bg-[#1e293b] p-6">No projects found.</p>
      : <ul className="mt-8 space-y-3">{state.value.items.map(project => <li key={project.name}>
        <Link className="block rounded-xl border border-[#334155] bg-[#1e293b] p-5 shadow-sm hover:border-[#95e8b4] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]" to={`/projects/${encodeURIComponent(project.name)}`}>
          <span className="block font-semibold text-[#95e8b4]">{project.displayName}</span>
          <span className="mt-1 block text-sm text-[#c0cbd8]">{project.name}</span>
        </Link>
      </li>)}</ul>)}
  </section>
}

export function ProjectDetails() {
  const { name = '' } = useParams()
  const state = useApi<Project>(`/api/projects/${encodeURIComponent(name)}`)
  return <section aria-labelledby="project-title">
    <Breadcrumbs items={[
      { label: 'Projects', to: '/projects' },
      { label: state.kind === 'ready' ? state.value.displayName : name },
    ]} />
    {state.kind === 'loading' && <p className="mt-8" role="status">Loading project…</p>}
    {state.kind === 'error' && <p className="mt-8 text-[#ffb9c6]" role="alert">{state.message}</p>}
    {state.kind === 'ready' && <>
      <h1 id="project-title" className="mt-5 text-3xl font-semibold tracking-tight">{state.value.displayName}</h1>
      <dl className="mt-6 grid gap-4 rounded-xl border border-[#334155] bg-[#1e293b] p-6 sm:grid-cols-2">
        <div><dt className="text-sm text-[#c0cbd8]">Project ID</dt><dd className="mt-1 font-medium">{state.value.name}</dd></div>
        <div><dt className="text-sm text-[#c0cbd8]">Created</dt><dd className="mt-1 font-medium">{state.value.createdAt ? new Date(state.value.createdAt).toLocaleString() : 'Not available'}</dd></div>
      </dl>
      <h2 className="mt-8 text-xl font-semibold">Agents</h2>
      <p className="mt-4 text-[#c0cbd8]">Agent information is not available yet.</p>
    </>}
  </section>
}

