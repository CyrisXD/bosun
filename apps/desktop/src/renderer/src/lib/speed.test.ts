import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { sawText, speeds, turnDone, turnFailed } from './speed'

describe('turn speed', () => {
  let now = 0
  beforeEach(() => {
    now = 0
    vi.spyOn(performance, 'now').mockImplementation(() => now)
    for (const id of Object.keys(speeds)) delete speeds[id]
  })
  afterEach(() => vi.restoreAllMocks())

  it('is the output tokens over the time from the first words to the end', () => {
    sawText('m1')
    now = 2000
    turnDone('m1', 100)
    expect(speeds.m1).toEqual({ rate: 50, tokens: 100 })
  })

  it('is not shown for a turn that arrived whole', () => {
    sawText('m1')
    now = 100
    turnDone('m1', 100)
    expect(speeds.m1).toBeUndefined()
  })

  it('is not shown when the turn wrote nothing or failed', () => {
    sawText('m1')
    now = 2000
    turnDone('m1', 0)
    expect(speeds.m1).toBeUndefined()

    sawText('m2')
    now = 4000
    turnFailed('m2')
    turnDone('m2', 100)
    expect(speeds.m2).toBeUndefined()
  })
})
