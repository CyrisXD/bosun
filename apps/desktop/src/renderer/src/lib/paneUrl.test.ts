import { describe, expect, it } from 'vitest'
import { APP_DEVICE, isLoop, shown, toHost, toLoad } from './paneUrl'

const here = { local: true, url: 'ws://127.0.0.1:7717/rpc' }
const far = { local: false, url: 'ws://100.64.0.9:7717/rpc' }
/** Another machine's host, reached through a port of this computer (`ssh -L`). */
const tunnel = { local: false, url: 'ws://127.0.0.1:7777/rpc' }

describe('pane addresses', () => {
  it('leaves this computer\'s own host alone', () => {
    expect(toLoad(here, 'http://localhost:5173/')).toBe('http://localhost:5173/')
    expect(toHost(here, 'http://localhost:5173/a')).toBe('http://localhost:5173/a')
    expect(toLoad(here, '/files/k/index.html')).toBe('http://127.0.0.1:7717/files/k/index.html')
    expect(shown(here, 'http://127.0.0.1:7717/files/k/my%20page.html')).toBe('my page.html')
    expect(shown(here, 'http://localhost:5173/')).toBe('localhost:5173')
  })

  it('takes a remote host\'s localhost to that machine and back', () => {
    expect(toLoad(far, 'http://localhost:5173/x')).toBe('http://100.64.0.9:5173/x')
    expect(toHost(far, 'http://100.64.0.9:5173/x')).toBe('http://localhost:5173/x')
    expect(toHost(far, toLoad(far, '/files/k/a.html'))).toBe('http://localhost:7717/files/k/a.html')
    expect(shown(far, 'http://localhost:7717/files/k/a.html')).toBe('a.html')
    expect(toHost(far, 'https://example.com/')).toBe('https://example.com/')
  })

  it('never gives a remote host this computer\'s own localhost', () => {
    for (const name of ['localhost', '127.0.0.1', '127.0.0.2', '[::1]', '0.0.0.0', 'localhost.', 'app.localhost', '[::ffff:127.0.0.1]']) {
      expect(new URL(toHost(far, `http://${name}:8384/`)).hostname, name).toBe(APP_DEVICE)
      expect(new URL(toHost(tunnel, `http://${name}:8384/`)).hostname, name).toBe(APP_DEVICE)
    }
    // Through a tunnel only the tunnelled port is the host's.
    expect(toHost(tunnel, 'http://127.0.0.1:7777/files/k/a.html')).toBe('http://localhost:7777/files/k/a.html')
    expect(toLoad(tunnel, toHost(tunnel, 'http://localhost:8384/'))).toBe('http://localhost:8384/')
    expect(shown(far, `http://${APP_DEVICE}:8384/`)).toBe('http://localhost:8384/ (this computer)')
    // A page cannot dress itself up as this computer.
    expect(shown(far, `https://evil.example/${APP_DEVICE}`)).toBe(`https://evil.example/${APP_DEVICE}`)
    expect(isLoop('localhost.evil.example')).toBe(false)
  })
})
