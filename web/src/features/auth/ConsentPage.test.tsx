import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { MockAuthApi } from '../../api/mock/MockAuthApi'
import { leavePage } from '../../shared/lib/leavePage'
import { renderApp } from '../../test/renderApp'

vi.mock('../../shared/lib/leavePage', () => ({ leavePage: vi.fn() }))

const QUERY = new URLSearchParams({
  client_id: 'c1',
  client_name: 'Claude',
  redirect_uri: 'https://claude.ai/api/mcp/auth_callback',
  code_challenge: 'abc',
  code_challenge_method: 'S256',
  scope: 'write',
  state: 's1',
  resource: 'https://drive.example/mcp',
}).toString()

const leftTo = () => new URL(vi.mocked(leavePage).mock.calls[0]![0])

describe('OAuth-Zustimmung', () => {
  beforeEach(() => vi.mocked(leavePage).mockClear())

  it('allows read-only access when asked to downgrade', async () => {
    const consent = vi.spyOn(MockAuthApi.prototype, 'consent')
    renderApp(`/oauth/zustimmung?${QUERY}`)
    expect(await screen.findByRole('heading', { name: 'Claude' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('checkbox', { name: 'Nur lesen' }))
    await userEvent.click(screen.getByRole('button', { name: 'Erlauben' }))
    await waitFor(() => expect(leavePage).toHaveBeenCalledOnce())
    expect(leftTo().origin).toBe('https://claude.ai')
    expect(leftTo().searchParams.get('code')).toBe('mock-read')
    expect(leftTo().searchParams.get('state')).toBe('s1')
    expect(consent).toHaveBeenCalledWith(expect.objectContaining({ client_name: 'Claude', scope: 'read' }), true)
    consent.mockRestore()
  })

  it('sends the refusal back to the client', async () => {
    renderApp(`/oauth/zustimmung?${QUERY}`)
    await userEvent.click(await screen.findByRole('button', { name: 'Ablehnen' }))
    await waitFor(() => expect(leavePage).toHaveBeenCalledOnce())
    expect(leftTo().searchParams.get('error')).toBe('access_denied')
  })

  it('shows where the code goes, since the name is chosen by the client', async () => {
    renderApp(`/oauth/zustimmung?${QUERY}`)
    expect(await screen.findByText('claude.ai')).toBeInTheDocument()
  })

  it('asks for read access only when no scope is given', async () => {
    const query = new URLSearchParams(QUERY)
    query.delete('scope')
    renderApp(`/oauth/zustimmung?${query}`)
    expect(await screen.findByRole('checkbox', { name: 'Nur lesen' })).toBeChecked()
    expect(screen.getByRole('checkbox', { name: 'Nur lesen' })).toBeDisabled()
  })

  it('never follows a redirect that is not https or loopback', async () => {
    const query = new URLSearchParams(QUERY)
    query.set('redirect_uri', 'javascript:alert(1)')
    renderApp(`/oauth/zustimmung?${query}`)
    await userEvent.click(await screen.findByRole('button', { name: 'Erlauben' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Anfrage ungültig')
    expect(leavePage).not.toHaveBeenCalled()
  })

  it('rejects an incomplete request without leaving', async () => {
    renderApp('/oauth/zustimmung?client_name=Claude')
    expect(await screen.findByRole('alert')).toHaveTextContent('Anfrage ungültig')
    expect(screen.queryByRole('button', { name: 'Erlauben' })).not.toBeInTheDocument()
  })

  it('asks for the passkey first and comes back with the full request', async () => {
    const { api, router } = renderApp(`/oauth/zustimmung?${QUERY}`)
    api.signedIn = false
    await waitFor(() => expect(router.state.location.pathname).toBe('/anmelden'))
    await userEvent.click(screen.getByRole('button', { name: 'Mit Passkey anmelden' }))
    await waitFor(() => expect(router.state.location.pathname).toBe('/oauth/zustimmung'))
    expect(router.state.location.search).toBe(`?${QUERY}`)
  })
})
