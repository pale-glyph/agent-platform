import { Link } from 'react-router'

type Breadcrumb = { label: string; to?: string }

export function Breadcrumbs({ items }: { items: Breadcrumb[] }) {
  return <nav className="breadcrumbs" aria-label="Breadcrumb">
    <ol>
      <li><Link to="/">Workspace</Link></li>
      {items.map((item, index) => <li key={index}>
        {item.to ? <Link to={item.to}>{item.label}</Link> : <span aria-current="page">{item.label}</span>}
      </li>)}
    </ol>
  </nav>
}
