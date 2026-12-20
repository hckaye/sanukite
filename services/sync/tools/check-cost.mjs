import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { unstable_readConfig } from 'wrangler'
import { checkCost as estimate, salesPlan } from '../src/cost.js'

const config = fileURLToPath(new URL('../wrangler.toml', import.meta.url))
const { vars } = unstable_readConfig({ config })
export const checkCost = input => estimate(input, vars)

if (import.meta.main) {
  if (process.argv.length !== 3) throw Error('node tools/check-cost.mjs scenario.json | --deployment')
  if (process.argv[2] === '--deployment') {
    console.log(salesPlan(vars) ? 'Official Sync sales plan passed' : 'Official Sync sales disabled')
  } else {
    const result = checkCost(JSON.parse(readFileSync(process.argv[2], 'utf8')))
    console.log(JSON.stringify(result,null,2))
    if (!result.affordableUnderAssumptions) process.exitCode=1
  }
}
