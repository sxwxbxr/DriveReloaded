import { render } from '@testing-library/react'
import { createMemoryRouter, RouterProvider } from 'react-router'
import { MockDriveApi } from '../api/mock/MockDriveApi'
import { ApiProvider } from '../app/ApiProvider'
import { appRoutes } from '../app/appRoutes'

/** Rendert die ganze Oberfläche an einer Adresse, mit frischen Mock-Daten. */
export function renderApp(path = '/ablage') {
  const api = new MockDriveApi()
  const router = createMemoryRouter(appRoutes(), { initialEntries: [path] })
  render(
    <ApiProvider api={api}>
      <RouterProvider router={router} />
    </ApiProvider>,
  )
  return { api, router }
}
