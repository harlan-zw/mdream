import { readFileSync } from 'node:fs'
import { createHtmlGrouper, htmlToMarkdown as groupedJs } from '@mdream/js/grouped'
import { withMinimalPreset } from '@mdream/js/preset/minimal'
import { describe, expect, it } from 'vitest'
import { definitionList } from '../../../src/grouped'
import * as node from '../../../src/grouped'
import * as native from '../../../src/index'
import * as wasm from '../../../src/wasm'
import { engines } from '../../utils/engines'

const { dl } = definitionList
const options = { plugins: { tagOverrides: { dl } } }
const simple = '<dl><dt>HTML</dt><dd>Language</dd></dl>'
const faq = '<section><h3>Why?</h3><p>First.</p><p>Second.</p></section>'
const faqRules = { section: { as: 'ol', groupBy: 'h3', tagOverrides: { h3: 'em', p: 'p' } } } as const
const filteredLabel = '<dl><dt>Label <strong hidden>hidden</strong><b class="skip">secret</b><strong class="omit">private</strong><strong>text</strong></dt><dd>value</dd></dl>'
const filter = { exclude: ['.skip', '.omit'] }
const javadoc = `<dl class="notes">
  <dt>Since:</dt><dd>1.2</dd>
  <dt>Parameters:</dt>
  <dd><code>name</code> - the name</dd>
  <dd><code>age</code> - the age</dd>
  <dt>Returns:</dt><dd>the greeting</dd>
</dl>`
const examples = [
  [simple, '- **HTML**: Language'],
  ['<dl><dt>A<script>:</script></dt><dd>B</dd></dl>', '- **A**: B'],
  ['<dl><dt>A:<style>x</style></dt><dd>B</dd></dl>', '- **A:** B'],
  ...['<!-->', '<!--->', '<!-- note --!>'].map(comment => [
    `<dl><dt>A</dt><dd>B</dd>${comment}<dt>C</dt><dd>D</dd><!-- end --></dl>`,
    '- **A**: B\n- **C**: D',
  ] as const),
  [`<a title=Bob's>x</a>${simple}`, 'x\n\n- **HTML**: Language'],
  ['<dl><dt>X</dt><dd><a href=https://example.com/>link</a></dd></dl>', '- **X**: [link](https://example.com/)'],
  [javadoc, '- **Since:** 1.2\n- **Parameters:**\n  - `name` - the name\n  - `age` - the age\n- **Returns:** the greeting'],
  [`<dl><dt>Web</dt><dd>${simple}</dd><dt>Runtime</dt><dd>JS</dd></dl>`, '- **Web**\n  - **HTML**: Language\n- **Runtime**: JS'],
  ['<dl><dt>Term with <strong>bold</strong></dt><dd><a href="/x">link</a></dd></dl>', '- **Term with bold**: [link](/x)'],
  ['<dl><dt>See <b>also:</b></dt><dd>🌱</dd></dl>', '- **See also:** 🌱'],
  ['<dl><dt>A<dd>B<dt>C<dd>D<dd>E</dl>', '- **A**: B\n- **C**\n  - D\n  - E'],
  ['<DL><DT> X </DT><!-- note --><DD> x </DD></DL>', '- **X**: x'],
  ['<dl><dt>X</dt><dd>one<p>two</p></dd></dl>', '- **X**\n\n  one\n\n  two'],
  ['<dl><dt>X</dt><dd><pre>foo()</pre></dd></dl>', '- **X**\n\n  ```\n  foo()\n  ```'],
  ['<dl><dt>X</dt><dd><a title=">" href="/x">link</a></dd></dl>', '- **X**: [link](/x ">")'],
] as const

async function* bytes(html: string) {
  for (const byte of new TextEncoder().encode(html))
    yield Uint8Array.of(byte)
}

describe.each(engines)('grouped lists $name', ({ engine }) => {
  it.each(['<dl class="keep">', '<section class="keep"><dl>'])('inherits inclusion from %s when checking punctuation', async (start) => {
    const html = `${start}<dt>A<span>:</span></dt><dd>B</dd><dt>C<span class="omit">:</span></dt><dd>D</dd></dl>${start.startsWith('<section') ? '</section>' : ''}`
    const opts = { plugins: { ...options.plugins, filter: { include: ['.keep'], exclude: ['.omit'] } } }
    const expected = '- **A:** B\n- **C**: D'
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })

  it.each(['<em>A:</em>', '<a href="/ref">A:</a>'])('keeps the separator in a visible formatted label %s', (label) => {
    const html = `<dl><dt>${label}</dt><dd>B</dd></dl>`
    expect(engine.htmlToMarkdown(html, { plugins: { ...options.plugins, filter } })).toBe(engine.htmlToMarkdown(html, options))
  })

  it.each(['<span hidden>:</span>', '<small class="skip">:</small>'])('ignores excluded punctuation in %s', async (child) => {
    const html = `<dl><dt>A${child}</dt><dd>B</dd></dl>`
    const opts = { plugins: { ...options.plugins, filter } }
    expect(engine.htmlToMarkdown(html, opts)).toBe('- **A**: B')
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(chunks)).join('')).toBe('- **A**: B')
  })

  it.each(examples)('groups %s across arbitrary byte boundaries', async (html, expected) => {
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), options)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })

  it.each([
    '<dl><dt>one</dt><dt>two</dt><dd>value</dd></dl>',
    '<dl><dd>no term</dd></dl>',
    '<dl><dt>ok</dt><dd>yes</dd><dt>missing</dt></dl>',
    '<dl><dt>ok</dt><dd>yes</dd><div>extra</div></dl>',
    '<dl><dt><p>block</p></dt><dd>value</dd></dl>',
    '<dl><dt>ok</dt><dd>yes</dd>',
    `<table><tr><td>${simple}</td><th>${simple}</th></tr></table>`,
    `<pre>${simple}</pre>`,
    `<textarea>${simple}</textarea>`,
    `<plaintext>${simple}</plaintext>`,
    `<script>const x = "${simple}"</script><p>after</p>`,
  ])('preserves the original rendering of %s', async (html) => {
    const expected = engine.htmlToMarkdown(html)
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), options)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })

  it('keeps single bullets on request', () => {
    const overrides = { dl: { ...dl, tagOverrides: { dt: 'strong', dd: 'li' } } }
    expect(engine.htmlToMarkdown(simple, { plugins: { tagOverrides: overrides } })).toBe('- **HTML**\n  - Language')
  })

  it('keeps paragraphs scoped to FAQ entries', () => {
    expect(engine.htmlToMarkdown(`${faq}<h3>Outside</h3>`, {
      plugins: { tagOverrides: faqRules },
    })).toBe('1. *Why?*\n\n   First.\n\n   Second.\n\n### Outside')
  })

  it('preserves headings needed for main content isolation', async () => {
    const html = `<p>Before</p>${faq}<footer>After</footer>`
    const expected = engine.htmlToMarkdown(html, { plugins: { isolateMain: true } })
    expect(expected).toContain('Second.')
    const opts = { plugins: { tagOverrides: faqRules, isolateMain: true } }
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
    expect(engine.htmlToMarkdown(`<main>${simple}</main>`, { plugins: { ...options.plugins, isolateMain: true } })).toBe('- **HTML**: Language')
  })

  it('respects explicit overrides', () => {
    const dt = { enter: '[', exit: ']' }
    expect(engine.htmlToMarkdown(simple, { plugins: { tagOverrides: { dl, dt } } }))
      .toBe(engine.htmlToMarkdown(simple, { plugins: { tagOverrides: { dt } } }))
  })

  it.each(['html', 'text'] as const)('leaves %s alone', (format) => {
    expect(engine.htmlToMarkdown(simple, { format, ...options })).toBe(engine.htmlToMarkdown(simple, { format }))
  })
})

it('preserves the FAQ boundary in both minimal presets', () => {
  const expected = native.htmlToMarkdown(faq, { minimal: true })
  expect(expected).toContain('Why?')
  expect(node.htmlToMarkdown(faq, { minimal: true, tagOverrides: faqRules })).toBe(expected)
  expect(groupedJs(faq, { ...withMinimalPreset(), tagOverrides: faqRules })).toBe(expected)
  expect(node.htmlToMarkdown(faq, { minimal: true, isolateMain: false, tagOverrides: faqRules })).toContain('1. *Why?*')
})

it('retains the native byte stream BOM policy', async () => {
  const input = () => ReadableStream.from(bytes('\uFEFF<h1>Title</h1>'))
  const converted = await Array.fromAsync(node.streamHtmlToMarkdown(input(), { tagOverrides: definitionList }))
  const expected = await Array.fromAsync(native.streamHtmlToMarkdown(input()))
  expect(converted.join('')).toBe(expected.join(''))
})

it('applies minimal exclusions before remapping containers or children', async () => {
  const html = '<main><nav><h3>Name</h3><p>Menu</p></nav><section><h3>Main</h3><footer>Hidden</footer><p>Keep</p></section></main>'
  const nav = { as: 'ul', groupBy: 'h3', tagOverrides: { h3: 'strong', p: 'p' } } as const
  const section = { ...nav, tagOverrides: { ...nav.tagOverrides, footer: 'p' } }
  const opts = { minimal: true, tagOverrides: { nav, section } }
  const expected = native.htmlToMarkdown(html, { minimal: true })
  expect(expected).toContain('Keep')
  expect(node.htmlToMarkdown(html, opts)).toBe(expected)
  const stream = node.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
  expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  expect(node.htmlToMarkdown(html, { ...opts, filter: false })).toContain('Hidden')
})

it('prepares a serialized preset for the unchanged WASM one-shot and streaming bindings', async () => {
  await wasm.default({ module_or_path: readFileSync(new URL('../../../wasm/mdream_edge_bg.wasm', import.meta.url)) })
  const tagOverrides = JSON.parse(JSON.stringify(definitionList))
  const isolate = createHtmlGrouper(faqRules, ['head,main,header,footer,h1,h2,h3,h4,h5,h6'])
  expect(wasm.htmlToMarkdown(isolate(faq, true), { isolateMain: true })).toBe(wasm.htmlToMarkdown(faq, { isolateMain: true }))
  for (const [html, expected] of [...examples, [filteredLabel, '- **Label text**: value'] as const]) {
    const opts = html === filteredLabel ? { filter } : {}
    const prepare = () => createHtmlGrouper(tagOverrides, opts.filter?.exclude)
    expect(wasm.htmlToMarkdown(prepare()(html, true), opts)).toBe(expected)
    const stream = new wasm.MarkdownStream(opts)
    const feed = prepare()
    let result = ''
    for (const char of html)
      result += stream.processChunk(feed(char))
    result += stream.processChunk(feed('', true))
    expect(result + stream.finish()).toBe(expected)
    stream.free()
  }
})

describe.each(engines)('group validation $name', ({ engine }) => {
  it('rejects an invalid list label', () => {
    const invalid = { ...dl, groupBy: 'other' }
    expect(() => engine.htmlToMarkdown(simple, { plugins: { tagOverrides: { dl: invalid } } })).toThrow(/label/)
  })
  it('escapes a join separator as text', () => {
    const literal = { ...dl, tagOverrides: { dt: 'strong', dd: { as: 'li', joinSingle: ' <br> ' } } } as const
    expect(engine.htmlToMarkdown(simple, { plugins: { tagOverrides: { dl: literal } } }))
      .toBe(engine.htmlToMarkdown('<ul><li><strong>HTML</strong> &lt;br> Language</li></ul>'))
  })
})

it('accepts the same JSON fixtures in JS, NAPI and WASM', async () => {
  await wasm.default({ module_or_path: readFileSync(new URL('../../../wasm/mdream_edge_bg.wasm', import.meta.url)) })
  const cases = JSON.parse(readFileSync(new URL('../../fixtures/grouped-lists.json', import.meta.url), 'utf8'))
  for (const { html, options, expected } of cases) {
    for (const { engine } of engines)
      expect(engine.htmlToMarkdown(html, { plugins: options })).toBe(expected)
    expect(wasm.htmlToMarkdown(createHtmlGrouper(options.tagOverrides)(html, true))).toBe(expected)
  }
})

describe.each(engines)('group boundaries $name', ({ engine }) => {
  it('does not infer end tags for arbitrary group children', async () => {
    const section = { as: 'ul', groupBy: 'span', tagOverrides: { span: 'strong', div: 'p' } } as const
    const html = '<section><span class="private">Name<div>Secret</div></section>'
    const opts = { plugins: { tagOverrides: { section } } }
    expect(engine.htmlToMarkdown(html, opts)).toBe(engine.htmlToMarkdown(html))
    const filtered = { plugins: { ...opts.plugins, filter: { exclude: ['.private'] } } }
    expect(engine.htmlToMarkdown(html, filtered)).not.toContain('Secret')
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), filtered)
    expect((await Array.fromAsync(stream)).join('')).not.toContain('Secret')
  })

  it.each(['', '<template><div></div></template>', '<button><div></div></button>', '<template><template><p></p></template></template>'])('keeps inline groups inside excluded paragraphs after %s', async (boundary) => {
    const span = { as: 'ul', groupBy: 'b', tagOverrides: { b: 'strong', i: 'li' } } as const
    const html = `<p class="private">${boundary}<span><b>Name</b><i>Secret</i></span></p><span><b>Public</b><i>Visible</i></span>`
    const opts = { plugins: { tagOverrides: { span }, filter: { exclude: ['.private'] } } }
    const expected = '- **Public**\n  - Visible'
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
    const nested = '<dl><dt>Public</dt><dd><p class="private"><span><b>Name</b><i>Secret</i></span></p></dd></dl>'
    expect(engine.htmlToMarkdown(nested, { plugins: { ...opts.plugins, tagOverrides: { span, dl } } })).not.toContain('Secret')
  })

  it.each([
    ['<dl><dt>A</dt><dd>B</dd></dl/>', '- **A**: B'],
    ['<dl><dt>X</dt><dd><ul><li>a<li>b</ul></dd></dl>', '- **X**\n  - a\n  - b'],
    ['<dl><dt>X</dt><dd><p>One<p>Two</dd></dl>', '- **X**\n\n  One\n\n  Two'],
    [`<table><tr><td>x</table>${simple}`, '| x |\n| --- |\n\n- **HTML**: Language'],
  ])('resumes grouping after implied closes in %s', async (html, expected) => {
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), options)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })

  it('keeps filterable attributes on the container and definitions', () => {
    const html = '<dl class="skip"><dt>A</dt><dd>secret</dd></dl><dl><dt>X</dt><dd class="skip">hidden</dd><dd>public</dd></dl>'
    const result = engine.htmlToMarkdown(html, { plugins: { ...options.plugins, filter: { exclude: ['.skip'] } } })
    expect(result).toBe('- **X**\n  - public')
  })

  it('preserves source names for filters and extraction', async () => {
    const opts = { plugins: { filter: { exclude: ['dd'] } } }
    const expected = engine.htmlToMarkdown(simple, opts)
    const grouped = { plugins: { ...options.plugins, ...opts.plugins } }
    expect(engine.htmlToMarkdown(simple, grouped)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(simple)), grouped)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
    const terms: string[] = []
    engine.htmlToMarkdown(simple, { plugins: { ...options.plugins, extraction: {
      dt: node => terms.push(node.textContent),
    } } })
    expect(terms).toEqual(['HTML'])
  })

  it('keeps commas in selector attributes', () => {
    const filter = { exclude: ['a[title="a,dl.x"]'] }
    expect(engine.htmlToMarkdown(simple, { plugins: { ...options.plugins, filter } })).toBe('- **HTML**: Language')
  })

  it.each(['ul', 'li', 'strong', 'strong.test', 'span', 'div', 'p'])('does not select generated %s elements', async (tag) => {
    const html = '<dl><dt class="test">A</dt><dd class="test">value</dd><dt>B</dt><dd class="test">text<ol><li>nested</li></ol></dd></dl>'
    const filter = { include: [tag] }
    const expected = engine.htmlToMarkdown(html, { plugins: { filter } })
    const opts = { plugins: { ...options.plugins, filter } }
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
    const values: string[] = []
    engine.htmlToMarkdown(simple, { plugins: { ...options.plugins, extraction: {
      [tag]: node => values.push(node.textContent),
    } } })
    expect(values).toEqual([])
  })

  it.each(['b', 'p[title="["], b', 'p[title="\'"], b'])('keeps bare nested emphasis visible to %s', async (selector) => {
    const html = '<dl><dt>Label <b>secret</b></dt><dd>body</dd></dl>'
    const opts = { plugins: { ...options.plugins, filter: { exclude: [selector] } } }
    expect(engine.htmlToMarkdown(html, opts)).not.toContain('secret')
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(chunks)).join('')).not.toContain('secret')
    const values: string[] = []
    engine.htmlToMarkdown(html, { plugins: { ...options.plugins, extraction: {
      [selector]: node => values.push(node.textContent),
    } } })
    expect(values).toEqual(['secret'])
  })

  it('filters nested emphasis before rendering the label', async () => {
    const opts = { plugins: { ...options.plugins, filter } }
    const expected = '- **Label text**: value'
    expect(engine.htmlToMarkdown(filteredLabel, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(filteredLabel)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  })

  it('falls back on a large group and resumes with the next container', async () => {
    const huge = `<dl><dt>A</dt><dd>${'🪴'.repeat(262144)}</dd></dl>`
    const html = `${huge}<p>Then</p>${simple}`
    const expected = engine.htmlToMarkdown(`${huge}<p>Then</p><ul><li><strong>HTML</strong>: Language</li></ul>`)
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const stream = ReadableStream.from([huge.slice(0, -10), huge.slice(-10), '<p>Then</p>', simple])
    expect((await Array.fromAsync(engine.streamHtmlToMarkdown(stream, options))).join('')).toBe(expected)
  })
})

describe.each(engines)('oversized tag $name', ({ engine }) => {
  it('disables grouping after an oversized token in any chunk layout', async () => {
    const head = '<div data-test="'
    const attribute = '🌱'.repeat(262144)
    const tail = `">test</div>${simple}`
    const html = head + attribute + tail
    const expected = engine.htmlToMarkdown(html)
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from([head, attribute, tail]), options)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })
})
