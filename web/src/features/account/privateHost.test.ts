import { describe, expect, it } from 'vitest'
import { isPrivateHost } from './privateHost'

describe('isPrivateHost', () => {
  it('flags tailnet, home network and local addresses', () => {
    for (const host of ['raspberrypi.tailfbe5ac.ts.net', 'localhost', 'nas.local', '100.64.0.1', '100.127.9.9', '192.168.1.20', '10.0.0.5', '172.16.0.1', '172.31.255.1', '127.0.0.1']) {
      expect(isPrivateHost(host), host).toBe(true)
    }
  })

  it('lets public names and addresses through', () => {
    for (const host of ['drive.sweber.dev', '100.128.0.1', '172.32.0.1', '8.8.8.8', 'ts.net.example.com']) {
      expect(isPrivateHost(host), host).toBe(false)
    }
  })
})
