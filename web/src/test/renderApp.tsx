import { MockVaultApi } from '../api/mock/MockVaultApi'
import { render } from '@testing-library/react'
import { createMemoryRouter, RouterProvider } from 'react-router'
import { MockAdminApi } from '../api/mock/MockAdminApi'
import { MockAuthApi } from '../api/mock/MockAuthApi'
import { MockDriveApi } from '../api/mock/MockDriveApi'
import { ApiProvider } from '../app/ApiProvider'
import { appRoutes } from '../app/appRoutes'

/** Rendert die ganze Oberfläche an einer Adresse, mit frischen Mock-Daten. */
export function renderApp(path = '/ablage') {
  const api = new MockDriveApi()
  const admin = new MockAdminApi(undefined, api)
  const vault = new MockVaultApi()
  const router = createMemoryRouter(appRoutes(), { initialEntries: [path] })
  render(
    <ApiProvider apis={{ drive: api, admin, auth: new MockAuthApi(api), vault }}>
      <RouterProvider router={router} />
    </ApiProvider>,
  )
  return { api, admin, router, vault }
}
