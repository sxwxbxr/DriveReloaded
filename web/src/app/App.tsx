import { useState } from 'react'
import { createBrowserRouter, RouterProvider } from 'react-router'
import type { DriveApi } from '../api/DriveApi'
import { ApiProvider } from './ApiProvider'
import { appRoutes } from './appRoutes'

export function App({ api }: { api: DriveApi }) {
  const [router] = useState(() => createBrowserRouter(appRoutes()))
  return (
    <ApiProvider api={api}>
      <RouterProvider router={router} />
    </ApiProvider>
  )
}
