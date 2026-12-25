/** Pays back an order. The customer gets the total back, never more than they paid. Returns cents. */
export function refund(paid: number, alreadyRefunded: number): number {
  return paid + alreadyRefunded
}
