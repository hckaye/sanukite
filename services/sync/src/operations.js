import { DAY, HttpError, requireThat, utcMonth } from './ledger.js'
import { r2Limits, salesPlan } from './cost.js'

// Exactly one named object for the service, never exposed on the public router.
// Each successful operation grant is final, even if R2
// fails, a reply is lost, or an account is evicted with unused prepaid units.
export class R2Budget {
  constructor(ctx, env) {
    this.storage = ctx.storage
    this.env = env
    this.storage.sql.exec('CREATE TABLE IF NOT EXISTS operations (month TEXT PRIMARY KEY, writes INTEGER, reads INTEGER, recovery INTEGER)')
    this.storage.sql.exec('CREATE TABLE IF NOT EXISTS seats (account TEXT PRIMARY KEY, retained INTEGER NOT NULL, pending TEXT, deadline INTEGER)')
    this.storage.sql.exec('CREATE INDEX IF NOT EXISTS mobileDeadline ON seats(deadline) WHERE deadline IS NOT NULL')
  }
  // One seat per account. A retained seat includes storage through deletion.
  // A Stripe reservation has no timer: only an authoritative final status frees it.
  seat({action, account, source, order}, now = Date.now()) {
    requireThat(typeof account === 'string' && /^[a-f0-9-]{36}$/.test(account))
    const db = this.storage.sql
    const pending = source === 'stripe' ? order : source
    return this.storage.transactionSync(() => {
      if (action === 'reserve') {
        const plan = salesPlan(this.env)
        requireThat(plan, 503)
        requireThat(Object.values(this.remaining(utcMonth(now))).every(n => n > 0), 429)
        requireThat(['apple','play'].includes(source) || source === 'stripe' && /^[a-f0-9-]{36}$/.test(order))
        db.exec('DELETE FROM seats WHERE retained=0 AND deadline<=?', now)
        db.exec('UPDATE seats SET pending=NULL,deadline=NULL WHERE deadline<=?', now)
        const row = db.exec('SELECT * FROM seats WHERE account=?',account).toArray()[0]
        requireThat(!row?.pending || row.pending === pending, 409)
        if (!row) requireThat(db.exec('SELECT COUNT(*) AS n FROM seats').toArray()[0].n < plan.peakSeats, 429)
        const deadline = source === 'stripe' ? null : row?.deadline ?? now + DAY
        db.exec('INSERT INTO seats VALUES(?,0,?,?) ON CONFLICT(account) DO UPDATE SET pending=excluded.pending,deadline=excluded.deadline',
          account,pending,deadline)
        return {account,source,reservedUntil:deadline}
      }
      if (action === 'retain') {
        // Verified purchases (including late approvals) are an obligation even
        // when sales stop. Any excess closes admission for subsequent orders.
        db.exec('INSERT INTO seats VALUES(?,1,NULL,NULL) ON CONFLICT(account) DO UPDATE SET retained=1', account)
      } else if (action === 'release') {
        db.exec('UPDATE seats SET retained=0 WHERE account=?', account)
      } else if (action === 'delete') {
        db.exec('DELETE FROM seats WHERE account=?', account)
      } else requireThat(action === 'cancel' && source === 'stripe' && order)
      if (pending) db.exec('UPDATE seats SET pending=NULL,deadline=NULL WHERE account=? AND pending=?',account,pending)
      db.exec('DELETE FROM seats WHERE account=? AND retained=0 AND pending IS NULL',account)
      return {account}
    })
  }
  remaining(month) {
    const limits = r2Limits(this.env)
    const row = this.storage.sql.exec('SELECT * FROM operations WHERE month=?', month).toArray()[0]
    const writes = limits.writes - (row?.writes ?? 0)
    const reads = limits.reads - (row?.reads ?? 0)
    const recovery = limits.recovery - (row?.recovery ?? 0)
    // Enforce the combined B ceiling even after an operator changes the split.
    const total = reads + recovery
    return { writes, reads: Math.min(reads, total), recovery: Math.min(recovery, total) }
  }
  grant(kind, now = Date.now()) {
    const month = utcMonth(now)
    return this.storage.transactionSync(() => {
      const remaining = this.remaining(month)
      requireThat(Object.hasOwn(remaining, kind))
      const available = remaining[kind]
      requireThat(available > 0, 429)
      // Amortize SQL writes for imports. Near exhaustion allocate singly so a
      // single account cannot capture the last block and leave it unused.
      const count = available >= 64 ? 16 : 1
      this.storage.sql.exec(`INSERT INTO operations VALUES(?,?,?,?) ON CONFLICT(month) DO UPDATE SET ${kind}=${kind}+?`,
        month, kind === 'writes' ? count : 0, kind === 'reads' ? count : 0, kind === 'recovery' ? count : 0, count)
      return { month, count }
    })
  }
  async fetch(request) {
    try {
      const kind = new URL(request.url).pathname.slice(1)
      requireThat(request.method === 'POST', 405)
      if (kind === 'seat') return Response.json(this.seat(await request.json()))
      return Response.json(this.grant(kind))
    } catch (error) {
      return new Response(null, { status: error instanceof HttpError ? error.status : 503 })
    }
  }
}

export class Allowance {
  constructor(namespace) {
    this.namespace = namespace
    this.blocks = new Map()
    this.pending = new Map()
  }
  async request(kind, body) {
    const object = this.namespace.get(this.namespace.idFromName('service-r2-budget'))
    const result = await object.fetch('https://budget.internal/' + kind, { method:'POST', body })
    requireThat(result.ok, [409,429].includes(result.status) ? result.status : 503)
    return result.json()
  }
  seat(action,account,source,order) {
    return this.request('seat',JSON.stringify({action,account,source,order}))
  }
  async refill(kind) {
    const block = await this.request(kind)
    requireThat(block.month === utcMonth() && [1, 16].includes(block.count), 503)
    this.blocks.set(kind, block)
  }
  async take(kind) {
    for (;;) {
      const block = this.blocks.get(kind)
      if (block?.month === utcMonth() && block.count > 0) {
        block.count--
        return
      }
      // Concurrent handlers share only the refill, never the same unit.
      if (!this.pending.has(kind)) {
        this.pending.set(kind, this.refill(kind).finally(() => this.pending.delete(kind)))
      }
      await this.pending.get(kind)
    }
  }
}
