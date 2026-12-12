import { describe, expect, it } from 'vitest'
import { pictureUrl } from './picture'

const b64 = (bytes: number[]) => btoa(String.fromCharCode(...bytes))

describe('pictureUrl', () => {
  it('names the type from the first bytes', () => {
    expect(pictureUrl(b64([0x89, 0x50, 0x4e, 0x47]))).toMatch(/^data:image\/png;base64,/)
    expect(pictureUrl(b64([0xff, 0xd8, 0xff, 0xe0]))).toMatch(/^data:image\/jpeg;base64,/)
    expect(pictureUrl(b64([...'GIF89a'].map((c) => c.charCodeAt(0))))).toMatch(/^data:image\/gif;base64,/)
    expect(pictureUrl(b64([...'RIFF\0\0\0\0WEBP'].map((c) => c.charCodeAt(0))))).toMatch(/^data:image\/webp;base64,/)
  })
})
