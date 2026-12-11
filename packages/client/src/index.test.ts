import { expect, test } from 'vitest'
import { PROTOCOL_VERSION } from './index'

test('protocol version is set', () => {
  expect(PROTOCOL_VERSION).toBeGreaterThanOrEqual(1)
})
