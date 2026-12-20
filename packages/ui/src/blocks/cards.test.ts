import { mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { nextTick } from 'vue'
import { ApprovalCard, DecisionCard, cardFailed } from '../index'
import SignInCard from './SignInCard.vue'

beforeEach(() => vi.useFakeTimers())
afterEach(() => vi.useRealTimers())

const approval = (cardId: string) => mount(ApprovalCard, { props: { cardId, intent: 'Atlas wants to use Bash', preview: 'ls', decision: null, always: true } })

test('a pressed card button says so at once and takes no second press', async () => {
  const card = approval('card_a')
  const [allow, always, deny, never] = card.findAll('button')
  await allow!.trigger('click')
  expect(card.emitted('answer')).toEqual([['card_a', 'allow']])
  expect(allow!.text()).toBe('Allowing…')
  expect(card.attributes('data-sent')).toBe('allow')
  for (const b of [allow, always, deny, never]) expect(b!.attributes('disabled')).toBeDefined()
  await deny!.trigger('click')
  expect(card.emitted('answer')).toHaveLength(1)

  // The answer landed: the card shows it and the buttons are gone.
  await card.setProps({ decision: 'allow' })
  expect(card.findAll('button')).toHaveLength(0)
  expect(card.text()).toContain('Allowed once')
  // No late "try again" appears on a card that was answered.
  vi.advanceTimersByTime(20_000)
  await nextTick()
  expect(card.find('[data-testid="card-error"]').exists()).toBe(false)
})

test('an answer that could not be given shows why and the buttons work again', async () => {
  const card = approval('card_b')
  await card.findAll('button')[2]!.trigger('click')
  expect(card.findAll('button')[2]!.text()).toBe('Denying…')
  cardFailed('card_b', 'this card is already expired')
  await nextTick()
  expect(card.get('[data-testid="card-error"]').text()).toBe('this card is already expired')
  expect(card.findAll('button')[0]!.attributes('disabled')).toBeUndefined()

  // Pressing again clears the old reason and sends again; the same reason can come back.
  await card.findAll('button')[0]!.trigger('click')
  expect(card.find('[data-testid="card-error"]').exists()).toBe(false)
  expect(card.emitted('answer')).toEqual([['card_b', 'deny'], ['card_b', 'allow']])
  cardFailed('card_b', 'this card is already expired')
  await nextTick()
  expect(card.get('[data-testid="card-error"]').text()).toBe('this card is already expired')
})

test('with no word back the buttons come back after ten seconds', async () => {
  const card = mount(DecisionCard, { props: { cardId: 'card_c', question: 'Tea or coffee?', options: ['Tea', 'Coffee'], answer: null } })
  await card.findAll('button')[1]!.trigger('click')
  expect(card.emitted('answer')).toEqual([['card_c', 'Coffee']])
  expect(card.text()).toContain('Sending…')
  expect(card.findAll('button')[0]!.attributes('disabled')).toBeDefined()
  vi.advanceTimersByTime(10_000)
  await nextTick()
  expect(card.get('[data-testid="card-error"]').text()).toBe('No word back yet. Try again.')
  expect(card.findAll('button')[0]!.attributes('disabled')).toBeUndefined()
})

test('a code card sends the typed code once, keeps it nowhere, and can decline', async () => {
  const { CodeCard } = await import('../index')
  const card = mount(CodeCard, { props: { cardId: 'card_c', entry: 'Mail', origin: 'https://mail.example.test', answer: null } })
  expect(card.text()).toContain('Sign-in code for mail.example.test')
  const [fill, decline] = card.findAll('button')
  expect(fill!.attributes('disabled')).toBeDefined()
  await card.get('[data-testid="code-input"]').setValue(' 482913 ')
  await card.get('form').trigger('submit')
  expect(card.emitted('answer')).toEqual([['card_c', '482913']])
  expect(card.attributes('data-sent')).toBe('fill')
  expect(card.html()).not.toContain('482913')
  await decline!.trigger('click')
  expect(card.emitted('answer')).toHaveLength(1)
  await card.setProps({ answer: 'given' })
  expect(card.find('input').exists()).toBe(false)
  expect(card.text()).toContain('Code filled in')

  const other = mount(CodeCard, { props: { cardId: 'card_d', entry: 'Mail', origin: 'https://mail.example.test', answer: null } })
  await other.findAll('button')[1]!.trigger('click')
  expect(other.emitted('answer')).toEqual([['card_d', '']])
})

test('a question the owner replied to instead shows that, with no buttons', () => {
  const card = mount(DecisionCard, { props: { cardId: 'card_q', question: 'Who gets the skills?', options: ['Game Lead', 'Concept Artist'], answer: 'skipped' } })
  expect(card.findAll('button')).toHaveLength(0)
  expect(card.text()).toContain('You replied instead')
})

test('a sign-in card that warns ahead of time says how long is left and can wait', async () => {
  const card = mount(SignInCard, { props: { cardId: 'card_s', agent: 'Claude Code', name: '', answer: null, daysLeft: 9 } })
  expect(card.text()).toContain('Sign-in ends soon')
  expect(card.get('[data-testid="signin-card-text"]').text()).toContain('ends in 9 days')
  expect(card.get('[data-testid="signin-stop"]').text()).toBe('Not now')
  await card.get('[data-testid="signin-again"]').trigger('click')
  expect(card.emitted('answer')).toEqual([['card_s', 'signin']])
  await card.setProps({ answer: 'signed_in' })
  expect(card.get('[data-testid="signin-answer"]').text()).toBe('Signed in again, good for another year')

  // Without days left it is the signed-out card, as before.
  const out = mount(SignInCard, { props: { cardId: 'card_t', agent: 'Claude Code', name: '', answer: null } })
  expect(out.text()).toContain('Signed out')
  expect(out.get('[data-testid="signin-stop"]').text()).toBe('Stop')
})
