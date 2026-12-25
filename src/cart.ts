export interface Line { price: number, quantity: number }

/** The total of a cart in cents. */
export function cartTotal(lines: readonly Line[]): number {
  return lines.reduce((sum, { price, quantity }) => sum + price * quantity, 0)
}
