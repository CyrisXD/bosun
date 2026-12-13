import { expect, test } from 'vitest'
import { resetsAt, shortTime, untilTime } from './time'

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

test('resetsAt names the clock time, and the day when it is not today', () => {
  const now = new Date(2026, 11, 13, 10, 0).getTime()
  const today = resetsAt(new Date(2026, 11, 13, 15, 40).getTime(), now)
  expect(today).toMatch(/15:40|3:40/)
  expect(resetsAt(new Date(2026, 11, 15, 9, 0).getTime(), now)).toMatch(/^\S+ .*(09|9):00/)
})
