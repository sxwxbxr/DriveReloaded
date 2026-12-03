import { act, renderHook, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { useLoad } from './useLoad'

describe('useLoad', () => {
  it('loads, reloads on demand and on a new key', async () => {
    const load = vi.fn().mockResolvedValue(1)
    const { result, rerender } = renderHook(({ key }) => useLoad(load, key), { initialProps: { key: 'a' } })
    await waitFor(() => expect(result.current[0]).toEqual({ status: 'ready', data: 1 }))

    act(() => result.current[1]())
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2))
    rerender({ key: 'b' })
    await waitFor(() => expect(load).toHaveBeenCalledTimes(3))
  })

  it('reports errors', async () => {
    const { result } = renderHook(() => useLoad(() => Promise.reject(new Error('x')), 'k'))
    await waitFor(() => expect(result.current[0]).toMatchObject({ status: 'error', error: expect.any(Error) }))
  })
})
