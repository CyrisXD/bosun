import { describe, expect, it, vi } from 'vitest'

vi.stubGlobal('__APP_VERSION__', '0.0.0')
const { compareVersions } = await import('./version')

describe('compareVersions', () => {
  it('orders releases and pre-releases as semver does', () => {
    const order = ['0.1.0-alpha', '0.1.0-beta.1', '0.1.0-beta.2', '0.1.0-beta.10', '0.1.0-rc.1', '0.1.0', '0.1.1', '0.2.0', '1.0.0-beta.1', '1.0.0']
    for (let i = 0; i < order.length; i++) {
      for (let j = 0; j < order.length; j++) {
        expect(Math.sign(compareVersions(order[i]!, order[j]!)), `${order[i]} vs ${order[j]}`).toBe(Math.sign(i - j))
      }
    }
  })
  it('reads a leading v and ignores build details', () => {
    expect(compareVersions('v0.1.0', '0.1.0+abc')).toBe(0)
  })
})
