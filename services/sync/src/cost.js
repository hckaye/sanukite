// Estimates only. No network calls, billing credentials, or changes to the live service.

import { CAPACITY, requireThat } from './ledger.js'

export function r2Limits(env) {
  const count = key => {
    const n = Number(env[key])
    requireThat(/^(0|[1-9]\d*)$/.test(String(env[key])) && Number.isSafeInteger(n), 503)
    return n
  }
  const writes = count('R2_WRITE_BUDGET')
  const reads = count('R2_READ_BUDGET')
  const recovery = count('R2_RESERVED_READS')
  requireThat(recovery > 0 && recovery <= reads, 503)
  return { writes, reads: reads - recovery, recovery }
}

// Conservative launch scenario from docs/official-sync.md. Model every headcount
// independently, including a peak followed immediately by cancellations.
export function checkCost(input, vars) {
  const required = ['seats', 'maintenanceMinutes', 'hourlyYen', 'fixedYen', 'supportYen',
    'netYen', 'exchange', 'backupGB', 'unbudgetedYen', 'shutdownYen', 'fundedReserveYen',
    'freePrimaryGB','freeBackupGB','freeWrites','freeReads']
  for (const field of required) {
    if (!Number.isFinite(input[field]) || input[field] < 0 || input[field] > Number.MAX_SAFE_INTEGER)
      throw Error('Check ' + field)
  }
  const { seats, maintenanceMinutes, hourlyYen, fixedYen, supportYen, netYen, exchange,
    backupGB, unbudgetedYen, shutdownYen, fundedReserveYen,
    freePrimaryGB, freeBackupGB, freeWrites, freeReads } = input
  if (!Number.isSafeInteger(seats) || seats < 1 || seats > 1000000 || !hourlyYen || !netYen ||
      !exchange || backupGB < CAPACITY / 1e9 || freePrimaryGB > 10 || freeBackupGB > 10 ||
      freeWrites > 1000000 || freeReads > 10000000) throw Error('Check plan and free allowances')
  const budget = key => {
    const amount = Number(vars[key])
    if (!Number.isSafeInteger(amount) || amount < 1) throw Error('Check ' + key)
    return amount
  }
  const writes = budget('WRITE_BUDGET')
  // One primary read per backup. Retries and lost prepaid blocks may reduce availability.
  const reads = budget('READ_BUDGET') + writes
  const recovery = budget('RECOVERY_READ_BUDGET')
  const caps = r2Limits(vars)
  const operationSeats = Math.floor(Math.min(caps.writes / writes, caps.reads / reads, caps.recovery / recovery))
  const units = (used,free,unit=1) => Math.ceil(Math.max(0,used-free)/unit)
  // Price the entire approved service-wide ceiling even for one subscriber:
  // backup retries, grace exports and previously prepaid operations can overlap.
  const operationUSD = units(caps.writes,freeWrites,1e6)*4.50 +
    units(caps.reads+caps.recovery,freeReads,1e6)*0.36
  const yen = usd => Math.ceil(usd * exchange * 11 / 10)
  function infra(n) {
    const usd = units(n*CAPACITY/1e9,freePrimaryGB)*0.0185 +
      Math.max(0,n*backupGB-freeBackupGB)*0.00695 + operationUSD
    return yen(usd)
  }
  const overhead = fixedYen + maintenanceMinutes*hourlyYen/60 + unbudgetedYen
  // Keep two months of full storage/operation costs available separately. Do not
  // assume another subscription, future annual revenue or automatic cancellation of fixed fees.
  const exitCost = Math.ceil(2*(infra(seats)+overhead)+shutdownYen)
  const beforeMaintenance = n => n*(netYen-supportYen)-infra(n)-fixedYen-unbudgetedYen
  const margin = n => Math.floor(beforeMaintenance(n)-maintenanceMinutes*hourlyYen/60)
  let worst = 1, firstLoss = null, available = beforeMaintenance(1)
  for (let n=1; n<=seats; n++) {
    const monthly = beforeMaintenance(n)
    if (monthly<available) { available=monthly; worst=n }
    if (firstLoss===null && margin(n)<0) firstLoss=n
  }
  if (![exitCost,margin(worst),margin(seats)].every(Number.isSafeInteger)) throw Error('Cost exceeds numeric range')
  const need = Math.max(0,exitCost-fundedReserveYen)
  return { affordableUnderAssumptions: !firstLoss && !need && !fixedYen && seats<=operationSeats,
    maxMaintenanceMinutes:available<0 ? null : Math.floor(available*6000/hourlyYen)/100,
    operationCaps:caps, operationSeats, operationBudgetYen:yen(operationUSD),
    zeroUserFixedYen:fixedYen, firstLoss, worstSeats:worst, worstMonthlyYen:margin(worst),
    peakSeats:seats, peakMonthlyYen:margin(seats), peakInfraYen:infra(seats),
    exitCostYen:exitCost, reserveGapYen:need }
}

// Called by both the Wrangler build and the first-purchase routes. Use the
// actual limits in each environment, never a caller-provided pass/fail flag.
export function salesPlan(vars) {
  if (vars.SALES === 'off') return null
  if (vars.SALES !== 'on') throw Error('SALES must be off or on')
  let plan
  try { plan = JSON.parse(vars.COST_PLAN) }
  catch { throw Error('SALES requires COST_PLAN as JSON') }
  const result = checkCost(plan, vars)
  if (!result.affordableUnderAssumptions) throw Error('COST_PLAN rejected. Review tools/check-cost.mjs results.')
  return result
}
