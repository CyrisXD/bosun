import { expect, test } from 'vitest'
import { BOT_COLORS } from './index'

test('there are eight bot colours', () => {
  expect(BOT_COLORS).toHaveLength(8)
})
