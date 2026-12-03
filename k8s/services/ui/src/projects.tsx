import { useAuth } from '@clerk/react'
import { useEffect, useState } from 'react'
import { Link, useParams } from 'react-router'
import { Breadcrumbs } from './breadcrumbs'
import { Roles } from './roles'
import { Llms } from './llms'

type Project = { name: string; displayName: string; createdAt: string | null; agentNamespaces: { name: string }[] }
type LoadState<T> = { kind: 'loading' } | { kind: 'error'; message: string } | { kind: 'ready'; value: T }

function useApi<T>(path: string, refresh = 0): LoadState<T> {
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
        if (response.status === 404) throw new Error('The requested item was not found.')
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
  }, [path, getToken, userId, refresh])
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
      <div className="overview-grid">
        <Link className="overview-card" to={`/projects/${encodeURIComponent(name)}/agent-namespaces`}><span className="overview-card-icon" aria-hidden="true">◈</span><strong>Agent namespaces</strong><span>View agents and services in this project.</span><span className="overview-card-action">Open namespaces →</span></Link>
        <Link className="overview-card" to={`/projects/${encodeURIComponent(name)}/roles`}><span className="overview-card-icon" aria-hidden="true">◎</span><strong>Agent roles</strong><span>Define responsibilities and system instructions.</span><span className="overview-card-action">Manage roles →</span></Link>
        <Link className="overview-card" to={`/projects/${encodeURIComponent(name)}/llms`}><span className="overview-card-icon" aria-hidden="true">◇</span><strong>LLMs</strong><span>Manage endpoints, models, and credential references.</span><span className="overview-card-action">Manage LLMs →</span></Link>
      </div>
    </>}
  </section>
}


export function ProjectSection({ section }: { section: 'roles' | 'llms' | 'agent-namespaces' }) {
  const { name = '' } = useParams()
  const state = useApi<Project>(`/api/projects/${encodeURIComponent(name)}`)
  const title = section === 'roles' ? 'Agent roles' : section === 'llms' ? 'LLMs' : 'Agent namespaces'
  const base = `/projects/${encodeURIComponent(name)}`
  return <section aria-label={title}>
    <Breadcrumbs items={[{ label: 'Projects', to: '/projects' }, { label: state.kind === 'ready' ? state.value.displayName : name, to: base }, { label: title }]} />
    {state.kind === 'loading' && <p role="status">Loading project…</p>}
    {state.kind === 'error' && <p className="text-[#ffb9c6]" role="alert">{state.message}</p>}
    {state.kind === 'ready' && <>
      {section === 'roles' && <Roles key={name} project={name} />}
      {section === 'llms' && <Llms key={name} project={name} />}
      {section === 'agent-namespaces' && <><p className="section-eyebrow">Project</p><h1 className="section-title">Agent namespaces</h1><p className="section-intro">View agents and services in this project.</p>
        {state.value.agentNamespaces.length === 0 ? <p className="mt-8 text-[#c0cbd8]">No agent namespaces configured.</p> :
          <ul className="mt-8 space-y-3">{state.value.agentNamespaces.map(item => <li key={item.name}>
            <Link className="namespace-row" to={`${base}/agent-namespaces/${encodeURIComponent(item.name)}`}><span><strong>{item.name}</strong><small>Agent namespace</small></span><span aria-hidden="true">→</span></Link>
          </li>)}</ul>}
      </>}
    </>}
  </section>
}


type Member = { role: string; health: 'healthy' | 'unhealthy' | 'unknown' }
type NamespaceDetails = { name: string; agents: Member[] | null; services: Member[] | null }
function roleLabel(role: string) {
  const labels: Record<string, string> = { 'llm-gateway': 'LLM Gateway', 'mcp-gateway': 'MCP Gateway', proxy: 'Proxy', agent: 'Agent', unknown: 'Unknown' }
  return labels[role] ?? role.replaceAll('-', ' ')
}
function Members({ title, items }: { title: string; items: Member[] | null }) {
  return <section className="mt-8" aria-label={title}>
    <h2 className="text-xl font-semibold">{title}</h2>
    {items === null ? <p className="mt-4 text-[#c0cbd8]" role="status">Information is not available yet.</p> : items.length === 0 ? <p className="mt-4 text-[#c0cbd8]">No {title.toLowerCase()} found.</p> :
      <div className="mt-4 overflow-x-auto rounded-xl border border-[#334155] bg-[#1e293b]"><table className="w-full text-left text-sm"><thead className="bg-[#0f172a]"><tr><th scope="col" className="p-4">Role</th><th scope="col" className="p-4">Health</th></tr></thead><tbody>{items.map((item, index) => <tr key={index} className="border-t border-[#334155]"><td className="p-4">{roleLabel(item.role)}</td><td className="p-4 capitalize">{item.health}</td></tr>)}</tbody></table></div>}
  </section>
}
export function AgentNamespaceDetails() {
  const { name = '', agentNamespace = '' } = useParams()
  const [refresh, setRefresh] = useState(0)
  const project = `/projects/${encodeURIComponent(name)}`
  const state = useApi<NamespaceDetails>(`/api${project}/agent-namespaces/${encodeURIComponent(agentNamespace)}`, refresh)
  return <section aria-labelledby="namespace-title">
    <Breadcrumbs items={[{ label: 'Projects', to: '/projects' }, { label: name, to: project }, { label: 'Agent namespaces', to: `${project}/agent-namespaces` }, { label: agentNamespace }]} />
    <div className="mt-5 flex flex-wrap items-center justify-between gap-4"><h1 id="namespace-title" className="text-3xl font-semibold tracking-tight">{agentNamespace}</h1>
      <button type="button" onClick={() => setRefresh(value => value + 1)} disabled={state.kind === 'loading'} className="rounded border border-[#4e8b65] px-4 py-2 text-sm font-medium text-[#95e8b4] disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]">Refresh</button></div>
    {state.kind === 'loading' && <p className="mt-8" role="status">Loading agents and services…</p>}
    {state.kind === 'error' && <p className="mt-8 text-[#ffb9c6]" role="alert">{state.message}</p>}
    {state.kind === 'ready' && <><Members title="Agents" items={state.value.agents} /><Members title="Services" items={state.value.services} /></>}
  </section>
}
