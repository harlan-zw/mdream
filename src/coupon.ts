/** Takes a coupon of 1 to 100 percent off a total. Returns whole cents. */
export function withCoupon(total: number, percentOff: number): number {
  return Math.round(total - total * percentOff)
}
