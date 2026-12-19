// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest'
import { renderMarkdown } from './markdown'

describe('pictures in text', () => {
  it('are links, never loaded on their own', () => {
    const html = renderMarkdown('![secret](https://evil.example/x.png?d=abc)')
    expect(html).not.toContain('<img')
    expect(html).toContain('href="https://evil.example/x.png?d=abc"')
  })
  it('stay pictures when they are inline data', () => {
    expect(renderMarkdown('![dot](data:image/png;base64,iVBORw0KGgo=)')).toContain('<img')
  })
})
