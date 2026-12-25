import assert from 'node:assert/strict'
import { test } from 'node:test'
import { shippingCost } from '../src/shipping.ts'

test('charges for a small order and not for a large one', () => {
  assert.equal(shippingCost(1000), 600)
  assert.equal(shippingCost(4999), 600)
  assert.equal(shippingCost(5000), 0)
  assert.equal(shippingCost(9000), 0)
})
