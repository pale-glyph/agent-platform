import { useAuth } from '@clerk/react'
import { useEffect, useState } from 'react'
import { Link, useParams } from 'react-router'
import { Breadcrumbs } from './breadcrumbs'

type AgentNamespace = { name: string; resourceLimits: { cpu: string; memory: string } }
type Project = { name: string; namespace: string; displayName: string; createdAt: string | null; agentNamespaces: AgentNamespace[] }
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
        if (response.status === 404) throw new Error('Project or agent namespace not found.')
        if (response.status === 409) throw new Error('A namespace is not owned by this project.')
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
    <p className="text-sm font-semibold uppercase tracking-widest text-[#95e8b4]">Kubernetes</p>
    <h1 id="projects-title" className="mt-2 text-3xl font-semibold tracking-tight">Projects</h1>
    <p className="mt-3 text-[#c0cbd8]">Projects configured in this cluster.</p>
    {state.kind === 'loading' && <p className="mt-8" role="status">Loading projects…</p>}
    {state.kind === 'error' && <p className="mt-8 text-[#ffb9c6]" role="alert">{state.message}</p>}
    {state.kind === 'ready' && (state.value.items.length === 0
      ? <p className="mt-8 rounded-xl border border-[#334155] bg-[#1e293b] p-6">No projects found.</p>
      : <ul className="mt-8 space-y-3">{state.value.items.map(project => <li key={`${project.namespace}/${project.name}`}>
        <Link className="block rounded-xl border border-[#334155] bg-[#1e293b] p-5 shadow-sm hover:border-[#95e8b4] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]" to={`/projects/${encodeURIComponent(project.namespace)}/${encodeURIComponent(project.name)}`}>
          <span className="block font-semibold text-[#95e8b4]">{project.displayName}</span>
          <span className="mt-1 block text-sm text-[#c0cbd8]">{project.namespace} / {project.name} · {project.agentNamespaces.length} agent namespaces</span>
        </Link>
      </li>)}</ul>)}
  </section>
}

export function ProjectDetails() {
  const { namespace = '', name = '' } = useParams()
  const state = useApi<Project>(`/api/projects/${encodeURIComponent(namespace)}/${encodeURIComponent(name)}`)
  return <section aria-labelledby="project-title">
    <Breadcrumbs items={[
      { label: 'Projects', to: '/projects' },
      { label: state.kind === 'ready' ? state.value.displayName : `${namespace} / ${name}` },
    ]} />
    {state.kind === 'loading' && <p className="mt-8" role="status">Loading project…</p>}
    {state.kind === 'error' && <p className="mt-8 text-[#ffb9c6]" role="alert">{state.message}</p>}
    {state.kind === 'ready' && <>
      <h1 id="project-title" className="mt-5 text-3xl font-semibold tracking-tight">{state.value.displayName}</h1>
      <dl className="mt-6 grid gap-4 rounded-xl border border-[#334155] bg-[#1e293b] p-6 sm:grid-cols-2">
        <div><dt className="text-sm text-[#c0cbd8]">Resource name</dt><dd className="mt-1 font-medium">{state.value.name}</dd></div>
        <div><dt className="text-sm text-[#c0cbd8]">Kubernetes namespace</dt><dd className="mt-1 font-medium">{state.value.namespace}</dd></div>
        <div><dt className="text-sm text-[#c0cbd8]">Created</dt><dd className="mt-1 font-medium">{state.value.createdAt ? new Date(state.value.createdAt).toLocaleString() : 'Not available'}</dd></div>
      </dl>
      <h2 className="mt-8 text-xl font-semibold">Agent namespaces</h2>
      {state.value.agentNamespaces.length === 0 ? <p className="mt-4 text-[#c0cbd8]">No agent namespaces configured.</p> :
        <div className="mt-4 overflow-x-auto rounded-xl border border-[#334155] bg-[#1e293b]"><table className="w-full text-left text-sm"><thead className="bg-[#0f172a]"><tr><th scope="col" className="p-4">Name</th><th scope="col" className="p-4">CPU limit</th><th scope="col" className="p-4">Memory limit</th></tr></thead><tbody>{state.value.agentNamespaces.map(agent => <tr key={agent.name} className="border-t border-[#334155]"><td className="p-4"><Link className="font-medium text-[#95e8b4] underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]" to={`/projects/${encodeURIComponent(namespace)}/${encodeURIComponent(name)}/agent-namespaces/${encodeURIComponent(agent.name)}`}>{agent.name}</Link></td><td className="p-4">{agent.resourceLimits.cpu}</td><td className="p-4">{agent.resourceLimits.memory}</td></tr>)}</tbody></table></div>}
    </>}
  </section>
}


type Pod = { name: string; phase: string; reason: string | null; readyContainers: number; totalContainers: number; restarts: number }
type NamespacePods = { namespace: string; exists: boolean; pods: Pod[] }
type AgentPods = { agent: NamespacePods; services: NamespacePods }

function PodsTable({ title, data }: { title: string; data: NamespacePods }) {
  return <section className="mt-8" aria-label={title}>
    <h2 className="text-xl font-semibold">{title}</h2>
    <p className="mt-1 text-sm text-[#c0cbd8]">Namespace: {data.namespace}</p>
    {!data.exists ? <p className="mt-4 text-[#c0cbd8]">Namespace has not been created.</p> : data.pods.length === 0 ? <p className="mt-4 text-[#c0cbd8]">No pods found.</p> :
      <div className="mt-4 overflow-x-auto rounded-xl border border-[#334155] bg-[#1e293b]"><table className="w-full text-left text-sm"><thead className="bg-[#0f172a]"><tr><th scope="col" className="p-4">Pod</th><th scope="col" className="p-4">Phase</th><th scope="col" className="p-4">Ready containers</th><th scope="col" className="p-4">Restarts</th></tr></thead><tbody>{data.pods.map(pod => <tr key={pod.name} className="border-t border-[#334155]"><td className="p-4">{pod.name}</td><td className="p-4">{pod.phase}{pod.reason ? ` · ${pod.reason}` : ''}</td><td className="p-4">{pod.readyContainers} / {pod.totalContainers}</td><td className="p-4">{pod.restarts}</td></tr>)}</tbody></table></div>}
  </section>
}

export function AgentNamespaceDetails() {
  const { namespace = '', name = '', agent = '' } = useParams()
  const [refresh, setRefresh] = useState(0)
  const base = `/projects/${encodeURIComponent(namespace)}/${encodeURIComponent(name)}`
  const state = useApi<AgentPods>(`/api${base}/agent-namespaces/${encodeURIComponent(agent)}/pods`, refresh)
  return <section aria-labelledby="agent-namespace-title">
    <Breadcrumbs items={[
      { label: 'Projects', to: '/projects' },
      { label: `${namespace} / ${name}`, to: base },
      { label: agent },
    ]} />
    <div className="mt-5 flex flex-wrap items-center justify-between gap-4"><h1 id="agent-namespace-title" className="text-3xl font-semibold tracking-tight">{agent}</h1>
      <button type="button" onClick={() => setRefresh(value => value + 1)} disabled={state.kind === 'loading'} className="rounded border border-[#4e8b65] px-4 py-2 text-sm font-medium text-[#95e8b4] disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]">Refresh</button></div>
    {state.kind === 'loading' && <p className="mt-8" role="status">Loading pod status…</p>}
    {state.kind === 'error' && <p className="mt-8 text-[#ffb9c6]" role="alert">{state.message}</p>}
    {state.kind === 'ready' && <><PodsTable title="Agent pods" data={state.value.agent} /><PodsTable title="Service pods" data={state.value.services} /></>}
  </section>
}
