import type { Line } from './cart.ts'

/** The average price of the lines in a cart, in cents. The page shows it below the total. */
export function averagePrice(lines: readonly Line[]): number {
  return Math.round(lines.reduce((sum, line) => sum + line.price, 0) / lines.length)
}
