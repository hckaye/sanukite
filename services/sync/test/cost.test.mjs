import test from 'node:test'
import assert from 'node:assert/strict'
import {checkCost} from '../tools/check-cost.mjs'
import {salesPlan} from '../src/cost.js'
import scenario from '../tools/cost.example.json' with {type:'json'}
import lowLoad from '../tools/cost.low-load.example.json' with {type:'json'}

test('a profitable full cohort cannot hide a loss for one subscriber or a shortfall after cancellation', () => {
  const loss=checkCost(scenario)
  assert.ok(loss.peakMonthlyYen>0)
  assert.equal(loss.firstLoss,1)
  assert.ok(loss.reserveGapYen>0)
  assert.equal(loss.affordableUnderAssumptions,false)
  const funded={...scenario,maintenanceMinutes:1,fundedReserveYen:10000}
  assert.equal(checkCost(funded).affordableUnderAssumptions,true)
  assert.equal(checkCost({...funded,shutdownYen:10000}).affordableUnderAssumptions,false)
  // Even one write over the remaining allowance incurs a complete billing block.
  assert.equal(checkCost({...funded,freeWrites:0}).firstLoss,1)
  assert.throws(()=>checkCost({...funded,maintenanceMinutes:null}))
})

test('the complete shared operation ceiling is prepaid, including protected reads',()=>{
  const funded={...scenario,maintenanceMinutes:0,fundedReserveYen:100000}
  const plan=checkCost(funded)
  const {writes,reads,recovery}=plan.operationCaps
  assert.equal(plan.operationBudgetYen,0)
  assert.equal(checkCost({...funded,freeWrites:writes-1}).operationBudgetYen,891)
  assert.equal(checkCost({...funded,freeReads:reads+recovery-1}).operationBudgetYen,72)
  const over=checkCost({...funded,seats:plan.operationSeats+1})
  assert.equal(over.firstLoss,null)
  assert.equal(over.affordableUnderAssumptions,false)
})

test('new sales require an explicit funded plan covering every seat and actual operation limits',()=>{
  const result=checkCost(lowLoad)
  assert.equal(result.affordableUnderAssumptions,true)
  assert.equal(result.maxMaintenanceMinutes,3.56)
  assert.equal(result.exitCostYen,1392)
  assert.equal(result.worstMonthlyYen,28)
  assert.equal(checkCost({...lowLoad,maintenanceMinutes:3.57,fundedReserveYen:5000}).firstLoss,1)
  const env={SALES:'on',WRITE_BUDGET:'1',READ_BUDGET:'1',RECOVERY_READ_BUDGET:'1',
    R2_WRITE_BUDGET:'3',R2_READ_BUDGET:'9',R2_RESERVED_READS:'3'}
  assert.equal(salesPlan({SALES:'off'}),null)
  assert.throws(()=>salesPlan({...env,SALES:'invalid'}))
  for(const COST_PLAN of [undefined,'','{','{}',JSON.stringify(scenario),
    JSON.stringify({...lowLoad,fundedReserveYen:1391})]){
    assert.throws(()=>salesPlan({...env,COST_PLAN}))
  }
  const approved={...env,COST_PLAN:JSON.stringify(lowLoad)}
  assert.equal(salesPlan(approved).operationSeats,3)
  assert.throws(()=>salesPlan({...approved,R2_WRITE_BUDGET:'2'}))
})
