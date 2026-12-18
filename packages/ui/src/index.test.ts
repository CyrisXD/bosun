import { mount } from '@vue/test-utils'
import { expect, test } from 'vitest'
import { BOT_COLORS, BOT_STATES, BlockView, BotFace, DecisionCard, cardsLast, faceForStatus, ticker } from './index'

test('there are eight agent colours and twelve face states', () => {
  expect(BOT_COLORS).toHaveLength(8)
  expect(BOT_STATES).toHaveLength(12)
})

test('BotFace draws every state and shares one animation loop', () => {
  const faces = BOT_STATES.map((state) => mount(BotFace, { props: { state, color: '#9a6bff', size: 28 } }))
  expect(ticker.size).toBe(BOT_STATES.length)
  for (const [i, face] of faces.entries()) {
    expect(face.find('svg').attributes('aria-label')).toBe(`Agent avatar, ${BOT_STATES[i]}`)
    expect(face.findAll('ellipse:not([data-sheen])')).toHaveLength(2)
  }
  faces.forEach((f) => f.unmount())
  expect(ticker.size).toBe(0)
})

test('a face is glass by default and classic on request', () => {
  const glass = mount(BotFace, { props: { still: true } })
  const classic = mount(BotFace, { props: { still: true, look: 'classic' } })
  expect(glass.find('svg').attributes('data-look')).toBe('glass')
  expect(glass.find('[data-sheen]').exists()).toBe(true)
  expect(classic.find('svg').attributes('data-look')).toBe('classic')
  expect(classic.find('[data-sheen]').exists()).toBe(false)
  glass.unmount()
  classic.unmount()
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

test('cards are drawn after the rest of a reply, in their own order, and keep their index', () => {
  const types = (blocks: { type: string }[]): string[] => cardsLast(blocks).map((b) => `${b.index}:${b.block.type}`)
  // The agent asked first and explained after: the explanation is read first.
  expect(types([{ type: 'decision' }, { type: 'text' }])).toEqual(['1:text', '0:decision'])
  // Tables, charts and tool lines stay where they are; cards keep the order they came in.
  expect(types([{ type: 'tools' }, { type: 'worker' }, { type: 'text' }, { type: 'table' }, { type: 'pr' }, { type: 'text' }, { type: 'approval' }])).toEqual([
    '0:tools',
    '2:text',
    '3:table',
    '5:text',
    '1:worker',
    '4:pr',
    '6:approval',
  ])
  expect(types([{ type: 'text' }, { type: 'budget' }, { type: 'vault' }])).toEqual(['0:text', '1:budget', '2:vault'])
  expect(cardsLast([])).toEqual([])
})
