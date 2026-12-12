// Print every sign-up as CSV: docker exec <container> node export.mjs > signups.csv
import { DatabaseSync } from 'node:sqlite'
const db = new DatabaseSync(process.env.DB_PATH ?? '/data/signups.db', { readOnly: true })
console.log('email,created_at')
for (const r of db.prepare('SELECT email, created_at FROM signups ORDER BY created_at').all()) console.log(`${r.email},${r.created_at}`)
