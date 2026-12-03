import { useState } from 'react'
import { createBrowserRouter, RouterProvider } from 'react-router'
import type { Apis } from '../api/createApi'
import { ApiProvider } from './ApiProvider'
import { appRoutes } from './appRoutes'

export function App({ apis }: { apis: Apis }) {
  const [router] = useState(() => createBrowserRouter(appRoutes()))
  return (
    <ApiProvider apis={apis}>
      <RouterProvider router={router} />
    </ApiProvider>
  )
}
