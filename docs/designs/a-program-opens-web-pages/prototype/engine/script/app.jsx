import { useState, useEffect } from 'react'; import { createRoot } from 'react-dom/client'
function App() {
  const [q, setQ] = useState(''), [found, setFound] = useState([]), [toast, setToast] = useState('')
  useEffect(() => { if (!q) return; const t = setTimeout(() => setFound([q]), 300); return () => clearTimeout(t) }, [q])
  return <div><h1>Cart</h1><input id="q" type="text" value={q} onChange={e => setQ(e.target.value)} /><ul id="l">{found.map(f => <li key={f}>{f}</li>)}</ul>
    <button id="pay" onClick={() => setTimeout(() => setToast('Thank you, order 1'), 20)}>Pay</button><p id="toast">{toast}</p>
    {Array.from({ length: 100 }, (_, i) => <div className="card" key={i}><b>Lamp</b> <span>12 EUR</span></div>)}</div>
}
createRoot(document.getElementById('root')).render(<App />)
