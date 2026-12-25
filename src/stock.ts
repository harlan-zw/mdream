import { readFile } from 'node:fs/promises'

/** How many pieces of each product are left, from a file that our own warehouse program writes. */
export async function readStock(file: string): Promise<Record<string, number>> {
  const stock = JSON.parse(await readFile(file, 'utf8')) as Record<string, number>
  return stock
}
