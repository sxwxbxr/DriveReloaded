import { describe, expect, it, vi } from 'vitest'
import { ApiError, NetworkError } from '../../api/types'
import { createLimiter, retrying } from './retry'

const signal = () => new AbortController().signal

describe('retrying', () => {
  it('retries network errors and 5xx until it works', async () => {
    const run = vi.fn().mockRejectedValueOnce(new NetworkError()).mockRejectedValueOnce(new ApiError('internal', '502')).mockResolvedValue('ok')
    const onRetry = vi.fn()
    expect(await retrying(run, signal(), onRetry, [0, 0, 0])).toBe('ok')
    expect(run.mock.calls.map((c) => c[0])).toEqual([0, 1, 2])
    expect(onRetry.mock.calls).toEqual([[1], [2]])
  })

  it('gives up after the last delay', async () => {
    const run = vi.fn().mockRejectedValue(new NetworkError())
    await expect(retrying(run, signal(), vi.fn(), [0, 0])).rejects.toBeInstanceOf(NetworkError)
    expect(run).toHaveBeenCalledTimes(3)
  })

  it('does not retry lasting errors', async () => {
    const run = vi.fn().mockRejectedValue(new ApiError('conflict', 'da'))
    await expect(retrying(run, signal(), vi.fn(), [0])).rejects.toMatchObject({ code: 'conflict' })
    expect(run).toHaveBeenCalledTimes(1)
  })

  it('stops waiting when cancelled', async () => {
    const controller = new AbortController()
    const run = vi.fn().mockRejectedValue(new NetworkError())
    const pending = retrying(run, controller.signal, () => controller.abort(), [60_000])
    await expect(pending).rejects.toBeDefined()
    expect(run).toHaveBeenCalledTimes(1)
  })
})

describe('createLimiter', () => {
  it('never runs more than the limit at once and runs everything', async () => {
    const limit = createLimiter(2)
    let active = 0
    let peak = 0
    const task = async () => {
      active++
      peak = Math.max(peak, active)
      await new Promise((r) => setTimeout(r, 1))
      active--
    }
    await Promise.all(Array.from({ length: 6 }, () => limit(task)))
    expect(peak).toBe(2)
  })
})
