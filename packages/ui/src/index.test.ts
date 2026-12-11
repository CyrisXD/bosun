import { mount } from '@vue/test-utils'
import { expect, test } from 'vitest'
import { BOT_COLORS, BOT_STATES, BlockView, BotFace, DecisionCard, faceForStatus, ticker } from './index'

test('there are eight bot colours and twelve face states', () => {
  expect(BOT_COLORS).toHaveLength(8)
  expect(BOT_STATES).toHaveLength(12)
})

test('BotFace draws every state and shares one animation loop', () => {
  const faces = BOT_STATES.map((state) => mount(BotFace, { props: { state, color: '#9a6bff', size: 28 } }))
  expect(ticker.size).toBe(BOT_STATES.length)
  for (const [i, face] of faces.entries()) {
    expect(face.find('svg').attributes('aria-label')).toBe(`Bot avatar, ${BOT_STATES[i]}`)
    expect(face.findAll('ellipse')).toHaveLength(2)
  }
  faces.forEach((f) => f.unmount())
  expect(ticker.size).toBe(0)
})

test('a still face stays out of the animation loop', () => {
  const face = mount(BotFace, { props: { state: 'error', still: true } })
  expect(ticker.size).toBe(0)
  face.unmount()
})

test('runtime status maps to a face', () => {
  expect(faceForStatus('waiting')).toBe('confused')
  expect(faceForStatus('working')).toBe('working')
  expect(faceForStatus('whatever')).toBe('idle')
})

test('a decision card offers its options, then shows the answer', async () => {
  const card = mount(DecisionCard, { props: { cardId: 'c1', question: 'Ship it?', options: ['Yes', 'No'], answer: null } })
  await card.findAll('button')[0]!.trigger('click')
  expect(card.emitted('answer')).toEqual([['c1', 'Yes']])
  await card.setProps({ answer: 'Yes' })
  expect(card.findAll('button')).toHaveLength(0)
  expect(card.text()).toContain('Yes')
})

test('BlockView renders rich blocks by type', () => {
  const table = mount(BlockView, { props: { block: { type: 'table', title: 'Tests', columns: ['suite', 'passed'], rows: [['core', '12']] } } })
  expect(table.find('[data-block="table"]').text()).toContain('core')
  const approval = mount(BlockView, {
    props: { block: { type: 'approval', card_id: 'c2', tool: 'Bash', intent: 'Deck wants to use Bash', preview: 'ls', decision: null, expires_at: null } },
  })
  expect(approval.findAll('button').map((b) => b.text())).toEqual(['Allow once', 'Always allow', 'Deny', 'Never allow'])
})
