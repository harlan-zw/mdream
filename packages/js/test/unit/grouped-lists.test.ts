import { htmlToMarkdown, streamHtmlToMarkdown, definitionList as tagOverrides } from '@mdream/js'
import { htmlToMarkdownSplitChunks } from '@mdream/js/splitter'
import { expect, it } from 'vitest'

it('keeps the first item together even when it exceeds the chunk size', () => {
  const html = '<dl><dt>Parameters:</dt><dd>A</dd><dd>B</dd><dt>X</dt><dd>Y</dd></dl>'
  const chunks = htmlToMarkdownSplitChunks(html, { tagOverrides, chunkSize: 18, chunkOverlap: 3 })
  expect(chunks.map(c => c.content)).toEqual(['- **Parameters:**\n  - A\n  - B', '- **X**: Y'])
})

it('supports custom source tags with a different separator', () => {
  const pairs = { as: 'ol', groupBy: 'key', tagOverrides: { key: 'em', value: { as: 'li', joinSingle: ' = ' } } } as const
  expect(htmlToMarkdown('<pairs><key>A</key><value>B</value></pairs>', { tagOverrides: { pairs } })).toBe('1. *A* = B')
})

it('releases preceding paragraphs before the list closes', async () => {
  let controller!: ReadableStreamDefaultController<string>
  const input = new ReadableStream<string>({
    start(c) {
      controller = c
    },
  })
  const result = streamHtmlToMarkdown(input, { tagOverrides })[Symbol.asyncIterator]()
  controller.enqueue('<p>Before</p><p>Next</p><dl><dt>Term</dt>')
  const first = await result.next()
  expect(first.value).toContain('Before')
  controller.enqueue('<dd>Value</dd></dl>')
  controller.close()
  let out = first.value
  for (let next = await result.next(); !next.done; next = await result.next())
    out += next.value
  expect(out).toBe('Before\n\nNext\n\n- **Term**: Value')
})
