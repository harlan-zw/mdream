import { htmlToMarkdown, streamHtmlToMarkdown } from '@mdream/js'
import { htmlToMarkdownSplitChunks } from '@mdream/js/splitter'
import { expect, it } from 'vitest'

const tagOverrides = {
  dl: {
    as: 'ul',
    groupBy: 'dt',
    tagOverrides: { dt: 'strong', dd: { as: 'li', joinSingle: ': ' } },
  },
} as const

it('retains headings in unrelated lists', () => {
  const html = '<dl><dt>A</dt><dd>B</dd></dl><ul><li><h2>Heading</h2><p>Body</p></li></ul>'
  const chunks = htmlToMarkdownSplitChunks(html, { tagOverrides, stripHeaders: false })
  expect(chunks.at(-1)?.metadata.headers?.h2).toBe('Heading')
})

it('keeps the enclosing code fence together when a group exceeds the chunk size', () => {
  const html = '<x><dl><dt>Term</dt><dd>A long definition inside a code fence</dd></dl></x>'
  const x = { enter: '```\n', exit: '\n```', isInline: false }
  const options = { tagOverrides: { ...tagOverrides, x }, chunkSize: 20, chunkOverlap: 0 }
  const chunks = htmlToMarkdownSplitChunks(html, options)
  expect(chunks.map(c => c.content)).toEqual([htmlToMarkdown(html, { tagOverrides: options.tagOverrides })])
})

it('leaves the stream unlocked after invalid grouping', async () => {
  const input = new ReadableStream<string>({ start: controller => controller.close() })
  const dl = { ...tagOverrides.dl, tagOverrides: { dt: 'invalid' } }
  await expect(Array.fromAsync(streamHtmlToMarkdown(input, { tagOverrides: { dl } }))).rejects.toThrow(/label/)
  expect(input.locked).toBe(false)
})

it('releases the input reader when the caller stops early', async () => {
  const input = new ReadableStream<string>({
    start(controller) {
      controller.enqueue('<p>Before</p><p>Next</p><dl><dt>Term</dt>')
    },
  })
  const result = streamHtmlToMarkdown(input, { tagOverrides })[Symbol.asyncIterator]()
  expect((await result.next()).value).toContain('Before')
  await result.return?.()
  expect(input.locked).toBe(false)
})

it('excludes discarded script text from the splitter budget', () => {
  const html = `<dl><dt>A</dt><dd><script>${'x'.repeat(1024 * 1024 + 1)}</script>B</dd></dl>`
  expect(htmlToMarkdownSplitChunks(html, { tagOverrides }).map(chunk => chunk.content)).toEqual(['- **A**: B'])
})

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
