import { expect, test } from 'vitest'
import { shortTime, untilTime } from './time'

test('short time labels', () => {
  const now = Date.UTC(2026, 11, 11, 12, 0, 0)
  expect(shortTime(now - 5_000, now)).toBe('now')
  expect(shortTime(now - 5 * 60_000, now)).toBe('5m')
  expect(shortTime(now - 3 * 3_600_000, now)).toBe('3h')
  expect(shortTime(null, now)).toBe('')
})

test('untilTime labels the future', () => {
  const now = Date.UTC(2026, 0, 10, 12)
  expect(untilTime(null, now)).toBe('')
  expect(untilTime(now - 5, now)).toBe('now')
  expect(untilTime(now + 5 * 60_000, now)).toBe('in 5m')
  expect(untilTime(now + 3 * 3_600_000, now)).toBe('in 3h')
})
