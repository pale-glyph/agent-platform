import { useAuth } from '@clerk/react'
import { useCallback, useEffect, useState } from 'react'
import type { FormEvent } from 'react'

type Llm = { name: string; version: string; displayName: string; url: string; models: string[]; defaultModel: string; credentialSecretRef: { name: string; key: string } }
type Draft = { name: string; displayName: string; url: string; modelLines: string; defaultModel: string; secretName: string; secretKey: string }
const blank: Draft = { name: '', displayName: '', url: '', modelLines: '', defaultModel: '', secretName: '', secretKey: '' }
const field = 'w-full rounded border border-[#475569] bg-[#0f172a] px-3 py-2 text-[#e2e8f0] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4]'
const button = 'rounded border border-[#4e8b65] px-3 py-2 text-sm font-medium text-[#95e8b4] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#95e8b4] disabled:opacity-50'

export function Llms({ project }: { project: string }) {
  const { getToken } = useAuth()
  const [items, setItems] = useState<Llm[]>([])
  const [loading, setLoading] = useState(true)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [message, setMessage] = useState('')
  const [editing, setEditing] = useState<Llm | null>(null)
  const [open, setOpen] = useState(false)
  const [draft, setDraft] = useState<Draft>(blank)
  const base = `/api/projects/${encodeURIComponent(project)}/llms`
  const load = useCallback(async (signal?: AbortSignal) => {
    const token = await getToken()
    if (!token) throw new Error('Please sign in again.')
    const response = await fetch(base, { signal, headers: { Authorization: `Bearer ${token}` } })
    if (!response.ok) throw new Error('LLMs could not be loaded.')
    const data: { items: Llm[] } = await response.json()
    if (!signal?.aborted) setItems(data.items)
  }, [base, getToken])
  useEffect(() => {
    const controller = new AbortController()
    setLoading(true)
    void load(controller.signal).catch(() => { if (!controller.signal.aborted) setError('LLMs could not be loaded.') }).finally(() => { if (!controller.signal.aborted) setLoading(false) })
    return () => controller.abort()
  }, [load])
  async function send(method: 'POST' | 'PATCH' | 'DELETE', name: string, body: object) {
    const token = await getToken()
    if (!token) throw new Error('Please sign in again.')
    const response = await fetch(method === 'POST' ? base : `${base}/${encodeURIComponent(name)}`, { method, headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
    if (!response.ok) {
      if (response.status === 409) throw new Error('This LLM has changed or already exists. Refresh and try again.')
      if (response.status === 400) throw new Error('Check the LLM fields and try again.')
      throw new Error('The LLM could not be saved. Please try again.')
    }
  }
  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const models = draft.modelLines.split('\n').map(s => s.trim()).filter(Boolean)
    if (!models.length || models.length > 100 || new Set(models).size !== models.length || !models.includes(draft.defaultModel)) { setError('Enter up to 100 distinct models and select a default from the list.'); return }
    setBusy(true); setError(''); setMessage('')
    const data = { ...(editing ? { version: editing.version } : { name: draft.name }), displayName: draft.displayName, url: draft.url, models, defaultModel: draft.defaultModel, credentialSecretRef: { name: draft.secretName, key: draft.secretKey } }
    try {
      await send(editing ? 'PATCH' : 'POST', draft.name, data)
      setOpen(false); setEditing(null); setDraft(blank); setMessage(editing ? 'LLM updated.' : 'LLM created.')
      try { await load() } catch { setError('The LLM was saved, but the list could not be refreshed.') }
    } catch (e) { setError(e instanceof Error ? e.message : 'The LLM could not be saved.') }
    finally { setBusy(false) }
  }
  async function remove(item: Llm) {
    if (!window.confirm(`Delete the LLM “${item.displayName}”?`)) return
    setBusy(true); setError(''); setMessage('')
    try { await send('DELETE', item.name, { version: item.version }); setMessage('LLM deleted.'); try { await load() } catch { setError('The LLM was deleted, but the list could not be refreshed.') } }
    catch (e) { setError(e instanceof Error ? e.message : 'The LLM could not be deleted.') }
    finally { setBusy(false) }
  }
  const models = draft.modelLines.split('\n').map(s => s.trim()).filter(Boolean)
  return <section className="resource-page" aria-labelledby="llms-heading">
    <div className="flex flex-wrap items-center justify-between gap-4"><h1 id="llms-heading" className="section-title">LLMs</h1><div className="flex gap-2"><button className={button} type="button" disabled={busy} onClick={() => { setLoading(true); setError(''); void load().catch(() => setError('LLMs could not be loaded.')).finally(() => setLoading(false)) }}>Refresh</button><button className={button} type="button" disabled={busy} onClick={() => { setEditing(null); setDraft(blank); setOpen(true); setError(''); setMessage('') }}>New LLM</button></div></div>
    <p className="mt-2 text-sm text-[#c0cbd8]">Configure an endpoint, models, and a credential reference for this project.</p>
    {message && <p className="mt-4 text-[#95e8b4]" role="status">{message}</p>}{error && <p className="mt-4 text-[#ffb9c6]" role="alert">{error}</p>}
    {open && <form className="mt-4 grid gap-3 rounded-xl border border-[#334155] bg-[#1e293b] p-5" onSubmit={event => void save(event)}>
      <h3 className="font-semibold">{editing ? 'Edit LLM' : 'New LLM'}</h3>
      <label htmlFor="llm-id">LLM ID</label><input id="llm-id" className={field} required disabled={!!editing || busy} maxLength={253} value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} aria-describedby="llm-id-hint" /><p id="llm-id-hint" className="text-sm text-[#c0cbd8]">Use lowercase letters, numbers, hyphens and periods.</p>
      <label htmlFor="llm-name">Name</label><input id="llm-name" className={field} required disabled={busy} maxLength={200} value={draft.displayName} onChange={e => setDraft({ ...draft, displayName: e.target.value })} />
      <label htmlFor="llm-url">Endpoint URL</label><input id="llm-url" type="url" className={field} required disabled={busy} maxLength={2048} value={draft.url} onChange={e => setDraft({ ...draft, url: e.target.value })} aria-describedby="llm-url-hint" /><p id="llm-url-hint" className="text-sm text-[#c0cbd8]">HTTPS only; omit credentials, query parameters and fragments.</p>
      <label htmlFor="llm-models">Models, one per line</label><textarea id="llm-models" className={field} required disabled={busy} value={draft.modelLines} onChange={e => setDraft({ ...draft, modelLines: e.target.value })} />
      <label htmlFor="llm-default">Default model</label><select id="llm-default" className={field} required disabled={busy} value={draft.defaultModel} onChange={e => setDraft({ ...draft, defaultModel: e.target.value })}><option value="">Select a model</option>{[...new Set(models)].map(model => <option key={model} value={model}>{model}</option>)}</select>
      <label htmlFor="llm-secret">Credential secret name</label><input id="llm-secret" className={field} required disabled={busy} maxLength={253} value={draft.secretName} onChange={e => setDraft({ ...draft, secretName: e.target.value })} aria-describedby="llm-secret-hint" /><p id="llm-secret-hint" className="text-sm text-[#c0cbd8]">Reference an existing project credential. Do not enter the credential value.</p>
      <label htmlFor="llm-secret-key">Credential key</label><input id="llm-secret-key" className={field} required disabled={busy} maxLength={253} value={draft.secretKey} onChange={e => setDraft({ ...draft, secretKey: e.target.value })} />
      <div className="flex gap-3"><button className={button} type="submit" disabled={busy}>{busy ? 'Saving…' : 'Save LLM'}</button><button className={button} type="button" disabled={busy} onClick={() => { setOpen(false); setEditing(null); setError('') }}>Cancel</button></div>
    </form>}
    {loading ? <p className="mt-4" role="status">Loading LLMs…</p> : error && !items.length ? null : !items.length ? <p className="mt-4 text-[#c0cbd8]">No LLMs configured.</p> : <ul className="mt-4 space-y-3">{items.map(item => <li key={item.name} className="rounded-xl border border-[#334155] bg-[#1e293b] p-5"><div className="flex flex-wrap justify-between gap-3"><div><h3 className="font-semibold text-[#95e8b4]">{item.displayName}</h3><p className="mt-1 text-sm text-[#c0cbd8]">{item.name}</p></div><div className="flex gap-2"><button type="button" className={button} disabled={busy} onClick={() => { setEditing(item); setDraft({ name: item.name, displayName: item.displayName, url: item.url, modelLines: item.models.join('\n'), defaultModel: item.defaultModel, secretName: item.credentialSecretRef.name, secretKey: item.credentialSecretRef.key }); setOpen(true); setError(''); setMessage('') }} aria-label={`Edit ${item.displayName}`}>Edit</button><button type="button" className={button} disabled={busy} onClick={() => void remove(item)} aria-label={`Delete ${item.displayName}`}>Delete</button></div></div><p className="mt-3 break-all">{item.url}</p><p className="mt-2 text-sm text-[#c0cbd8]">Models: {item.models.join(', ')} · Default: {item.defaultModel}</p></li>)}</ul>}
  </section>
}
