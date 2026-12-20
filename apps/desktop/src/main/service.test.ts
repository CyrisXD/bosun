import { describe, expect, it } from 'vitest'
import { systemdUnit } from './service'

describe('systemdUnit', () => {
  it('quotes paths with spaces and keeps systemd from reading % or $ in them', () => {
    const unit = systemdUnit('/home/me/My $Apps/bosund', '/home/me/.bosun 100%', '/usr/bin:/home/me/a"b')
    expect(unit).toContain('ExecStart="/home/me/My $$Apps/bosund"')
    expect(unit).toContain('Environment="BOSUN_HOME=/home/me/.bosun 100%%"')
    expect(unit).toContain('Environment="PATH=/usr/bin:/home/me/a\\"b"')
    expect(unit).toContain('WantedBy=default.target')
  })
})
