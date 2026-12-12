/** A stored shot as a data URL, typed from its first bytes (shots are PNG, JPEG, GIF or WebP). */
export function pictureUrl(base64: string): string {
  const type = base64.startsWith('/9j/')
    ? 'jpeg'
    : base64.startsWith('R0lG')
      ? 'gif'
      : base64.startsWith('UklG')
        ? 'webp'
        : 'png'
  return `data:image/${type};base64,${base64}`
}
