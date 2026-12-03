import { useAuth } from '@clerk/react'
import { useCallback, useEffect, useState } from 'react'
import type { FormEvent } from 'react'

type Role = { name: string; version: string; role: string; roleDescription: string; systemPrompt: string }
type Draft = Pick<Role, 'name' | 'role' | 'roleDescription' | 'systemPrompt'>
const empty: Draft = { name: '', role: '', roleDescription: '', systemPrompt: '' }
const field = 'w-full rounded border border-[#475569] bg-[#0f172a] px-3 py-2 text-[#e2e8f0] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]'
const button = 'rounded border border-[#4e8b65] px-3 py-2 text-sm font-medium text-[#95e8b4] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4] disabled:opacity-50'

export function Roles({ project }: { project: string }) {
  const { getToken } = useAuth()
  const [roles, setRoles] = useState<Role[]>([])
  const [loading, setLoading] = useState(true)
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState('')
  const [error, setError] = useState('')
  const [editing, setEditing] = useState<Role | null>(null)
  const [showForm, setShowForm] = useState(false)
  const [draft, setDraft] = useState<Draft>(empty)
  const base = `/api/projects/${encodeURIComponent(project)}/roles`
  const load = useCallback(async (signal?: AbortSignal) => {
    const token = await getToken()
    if (!token) throw new Error('Please sign in again.')
    const response = await fetch(base, { signal, headers: { Authorization: `Bearer ${token}` } })
    if (!response.ok) throw new Error('Roles could not be loaded.')
    const result: { items: Role[] } = await response.json()
    if (!signal?.aborted) setRoles(result.items)
  }, [base, getToken])
  useEffect(() => {
    const controller = new AbortController()
    setLoading(true)
    void load(controller.signal).catch(() => { if (!controller.signal.aborted) setError('Roles could not be loaded.') }).finally(() => { if (!controller.signal.aborted) setLoading(false) })
    return () => controller.abort()
  }, [load])
  async function send(method: 'POST' | 'PATCH' | 'DELETE', role: Draft | Role, version?: string) {
    const token = await getToken()
    if (!token) throw new Error('Please sign in again.')
    const body = method === 'DELETE' ? { version } : { ...(method === 'POST' ? { name: role.name } : { version }), role: role.role, roleDescription: role.roleDescription, systemPrompt: role.systemPrompt }
    const response = await fetch(method === 'POST' ? base : `${base}/${encodeURIComponent(role.name)}`, { method, headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
    if (!response.ok) {
      if (response.status === 403) throw new Error('You do not have permission to manage roles.')
      if (response.status === 409) throw new Error('This role has changed or already exists. Refresh and try again.')
      if (response.status === 400) throw new Error('Check the role fields and try again.')
      throw new Error('The role could not be saved. Please try again.')
    }
  }
  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!draft.role.trim() || !draft.roleDescription.trim() || !draft.systemPrompt.trim()) { setError('All fields are required.'); return }
    setBusy(true); setError(''); setMessage('')
    try {
      await send(editing ? 'PATCH' : 'POST', draft, editing?.version)
      setShowForm(false); setEditing(null); setDraft(empty)
      setMessage(editing ? 'Role updated.' : 'Role created.')
      try { await load() } catch { setError('The role was saved, but the list could not be refreshed.') }
    } catch (e) { setError(e instanceof Error ? e.message : 'The role could not be saved.') }
    finally { setBusy(false) }
  }
  async function remove(role: Role) {
    if (!window.confirm(`Delete the role “${role.role}”?`)) return
    setBusy(true); setError(''); setMessage('')
    try { await send('DELETE', role, role.version); setMessage('Role deleted.'); try { await load() } catch { setError('The role was deleted, but the list could not be refreshed.') } }
    catch (e) { setError(e instanceof Error ? e.message : 'The role could not be deleted.') }
    finally { setBusy(false) }
  }
  return <section className="resource-page" aria-labelledby="roles-heading">
    <div className="flex flex-wrap items-center justify-between gap-4"><h1 id="roles-heading" className="section-title">Agent roles</h1><div className="flex gap-2"><button className={button} type="button" disabled={busy} onClick={() => { setLoading(true); setError(''); void load().catch(() => setError('Roles could not be loaded.')).finally(() => setLoading(false)) }}>Refresh</button><button className={button} type="button" disabled={busy} onClick={() => { setEditing(null); setDraft(empty); setShowForm(true); setError(''); setMessage('') }}>New role</button></div></div>
    <p className="mt-2 text-sm text-[#c0cbd8]">Define responsibilities and system instructions for agents in this project.</p>
    {message && <p className="mt-4 text-[#95e8b4]" role="status">{message}</p>}
    {error && <p className="mt-4 text-[#ffb9c6]" role="alert">{error}</p>}
    {showForm && <form className="mt-4 grid gap-3 rounded-xl border border-[#334155] bg-[#1e293b] p-5" onSubmit={event => void save(event)}>
      <h3 className="font-semibold">{editing ? 'Edit role' : 'New role'}</h3>
      <label htmlFor="role-id">Role ID</label><input id="role-id" className={field} required disabled={!!editing || busy} maxLength={253} value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} aria-describedby="role-id-hint" /><p id="role-id-hint" className="text-sm text-[#c0cbd8]">Use lowercase letters, numbers, hyphens and periods.</p>
      <label htmlFor="role-title">Role</label><input id="role-title" className={field} required disabled={busy} maxLength={200} value={draft.role} onChange={e => setDraft({ ...draft, role: e.target.value })} />
      <label htmlFor="role-description">Role description</label><textarea id="role-description" className={field} required disabled={busy} maxLength={4096} value={draft.roleDescription} onChange={e => setDraft({ ...draft, roleDescription: e.target.value })} />
      <label htmlFor="role-prompt">System prompt</label><textarea id="role-prompt" className={`${field} min-h-32`} required disabled={busy} maxLength={65536} value={draft.systemPrompt} onChange={e => setDraft({ ...draft, systemPrompt: e.target.value })} />
      <div className="flex gap-3"><button className={button} type="submit" disabled={busy}>{busy ? 'Saving…' : 'Save role'}</button><button className={button} type="button" disabled={busy} onClick={() => { setShowForm(false); setEditing(null); setError('') }}>Cancel</button></div>
    </form>}
    {loading ? <p className="mt-4" role="status">Loading roles…</p> : error && roles.length === 0 ? null : roles.length === 0 ? <p className="mt-4 text-[#c0cbd8]">No roles configured.</p> : <ul className="mt-4 space-y-3">{roles.map(role => <li key={role.name} className="rounded-xl border border-[#334155] bg-[#1e293b] p-5"><div className="flex flex-wrap justify-between gap-3"><div><h3 className="font-semibold text-[#95e8b4]">{role.role}</h3><p className="mt-1 text-sm text-[#c0cbd8]">{role.name}</p></div><div className="flex gap-2"><button type="button" className={button} disabled={busy} onClick={() => { setEditing(role); setDraft(role); setShowForm(true); setMessage(''); setError('') }} aria-label={`Edit ${role.role}`}>Edit</button><button type="button" className={button} disabled={busy} onClick={() => void remove(role)} aria-label={`Delete ${role.role}`}>Delete</button></div></div><p className="mt-3 whitespace-pre-wrap">{role.roleDescription}</p><details className="mt-3"><summary className="cursor-pointer text-[#95e8b4]">System prompt</summary><p className="mt-2 whitespace-pre-wrap">{role.systemPrompt}</p></details></li>)}</ul>}
  </section>
}
