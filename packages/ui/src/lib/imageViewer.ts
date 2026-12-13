// One picture viewer for the whole app. A picture in the chat opens it with every picture of the
// chat around it, so ← and → step through them. The app says what Save, Open and Share do.
import { reactive } from 'vue'

export interface ViewerPicture {
  url: string
  alt: string
}

export interface ImageActions {
  /** Keep a copy (desktop: in Downloads). Returns a line to show, or null. */
  save?: (pic: ViewerPicture) => Promise<string | null>
  /** Open it in the system's own viewer (desktop: Preview). */
  open?: (pic: ViewerPicture) => Promise<void>
  /** The system share sheet (phone). */
  share?: (pic: ViewerPicture) => Promise<void>
}

export const viewer = reactive({
  open: false,
  list: [] as ViewerPicture[],
  index: 0,
  /** Where the keyboard was before, to give it back on close. */
  from: null as HTMLElement | null,
  actions: {} as ImageActions,
})

export function setImageActions(actions: ImageActions): void {
  viewer.actions = actions
}

/**
 * Open the viewer on the picture `img`, with every picture shown in the same chat (or page) as
 * the list, in the order the owner sees them. The same picture posted twice is in it twice.
 */
export function openPicture(img: HTMLImageElement, from?: HTMLElement | null): void {
  const scope = img.closest('[data-pictures]') ?? document
  const all = [...scope.querySelectorAll<HTMLImageElement>('img[data-block="image"]')].filter((e) => e.src)
  let index = all.indexOf(img)
  if (index < 0) {
    all.unshift(img)
    index = 0
  }
  viewer.list = all.map((e) => ({ url: e.src, alt: e.alt }))
  viewer.index = index
  viewer.from = from ?? (document.activeElement as HTMLElement | null)
  viewer.open = true
}

export function closePicture(): void {
  viewer.open = false
  const back = viewer.from
  viewer.from = null
  // Back to where the owner was, once the viewer has gone.
  requestAnimationFrame(() => back?.focus?.({ preventScroll: true }))
}

/** The picture's bytes as PNG, for the clipboard (it takes PNG only). */
export async function pictureAsPng(url: string): Promise<Blob> {
  const img = new Image()
  img.crossOrigin = 'anonymous'
  img.src = url
  await img.decode()
  const canvas = document.createElement('canvas')
  canvas.width = img.naturalWidth
  canvas.height = img.naturalHeight
  canvas.getContext('2d')!.drawImage(img, 0, 0)
  return await new Promise<Blob>((ok, fail) => canvas.toBlob((b) => (b ? ok(b) : fail(new Error('no picture'))), 'image/png'))
}

/** Zoom maths: the scale after a wheel step, kept between fit and 8×. */
export function zoomStep(scale: number, deltaY: number): number {
  const next = scale * Math.exp(-deltaY * 0.01)
  return Math.min(8, Math.max(1, next))
}

/** Keep a zoomed picture's offset so its edges never pull in past the frame. */
export function clampPan(offset: number, picture: number, frame: number, scale: number): number {
  const spare = Math.max(0, (picture * scale - frame) / 2)
  return Math.min(spare, Math.max(-spare, offset))
}
