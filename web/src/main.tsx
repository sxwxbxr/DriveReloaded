import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { createApis } from './api/createApi'
import { App } from './app/App'
import './styles/global.css'

const root = document.getElementById('root')
if (!root) throw new Error('Element #root fehlt in index.html')

createRoot(root).render(
  <StrictMode>
    <App apis={createApis()} />
  </StrictMode>,
)
