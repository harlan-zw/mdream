import { readFile } from 'node:fs/promises'

/** Reads the address labels that a customer uploads. Each line is one label. The printer needs a name on every label. */
export async function readLabels(file: string): Promise<{ name: string, city: string }[]> {
  const text = await readFile(file, 'utf8')
  return text.split('\n').map((line) => {
    const [name, city] = line.split(';')
    return { name: name!, city: city!.trim() }
  })
}
