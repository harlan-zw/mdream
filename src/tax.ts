/** Adds the tax to a price in cents. The rate is a percentage, such as 10. */
export function withTax(price: number, rate: number): number {
  return price + price * rate
}
