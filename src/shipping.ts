/** Shipping is free from 5000 cents. Below that it costs 600 cents. */
export function shippingCost(total: number): number {
  return total >= 5000 ? 0 : 600
}
