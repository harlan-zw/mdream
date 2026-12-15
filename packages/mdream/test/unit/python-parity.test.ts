import { expect, it } from 'vitest'
import cases from '../../../../crates/python/tests/parity.json'
import { htmlToMarkdown, streamHtmlToMarkdown } from '../../src'

it.each(cases)('matches the shared Python fixture for $name', async ({ html, markdown, node_options }) => {
  expect(htmlToMarkdown(html, node_options)).toBe(markdown)

  for (const size of [1, 3, 7, 64, 4096]) {
    const input = new ReadableStream<string>({
      start(controller) {
        for (let offset = 0; offset < html.length; offset += size)
          controller.enqueue(html.slice(offset, offset + size))
        controller.close()
      },
    })

    let output = ''
    for await (const chunk of streamHtmlToMarkdown(input, node_options))
      output += chunk
    expect(output, `chunk size ${size}`).toBe(markdown)
  }
})
