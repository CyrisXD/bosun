// The order a reply's blocks are drawn in.

/** Blocks the owner acts on: a question, an approval, a worker or pull request to open. */
const CARDS = new Set(['decision', 'approval', 'vault', 'code', 'budget', 'limit', 'sign_in', 'worker', 'pr'])

/**
 * A reply's blocks with its cards moved to the end, each with the index it has in the message.
 * An agent often calls the tool that makes a card before it writes the words that explain it;
 * read top to bottom, the explanation has to come first and the thing to press last. Everything
 * else (text, tables, charts, images) keeps its place, and cards keep their order.
 */
export function cardsLast<T extends { type: string }>(blocks: readonly T[]): { block: T; index: number }[] {
  const all = blocks.map((block, index) => ({ block, index }))
  return [...all.filter((b) => !CARDS.has(b.block.type)), ...all.filter((b) => CARDS.has(b.block.type))]
}
