import { readFileSync } from 'node:fs'
import { htmlToMarkdown as groupedJs } from '@mdream/js'
import { withMinimalPreset } from '@mdream/js/preset/minimal'
import { describe, expect, it } from 'vitest'
import * as native from '../../../src/index'
import * as wasm from '../../../src/wasm'
import { engines } from '../../utils/engines'

const dl = {
  as: 'ul',
  groupBy: 'dt',
  tagOverrides: { dt: 'strong', dd: { as: 'li', joinSingle: ': ' } },
} as const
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
  ['<dl><dt>&amp;lt;</dt><dd>&amp;#65; &amp;amp;lt;</dd></dl>', '- **\\&lt;**: \\&#65; \\&amp;lt;'],
  ['<dl><dt>Tag</dt><dd><code>&amp;lt;</code></dd><dd>&amp;lt;</dd></dl>', '- **Tag**\n  - `&lt;`\n  - \\&lt;'],
  ['<dl><dt>A</dt><dd><p>bar</p> <ul><li>one</li></ul></dd></dl>', '- **A**\n\n  bar\n  - one'],
  ['<dl><dt>Foo <strong class="x">bar</strong></dt><dd>Value</dd></dl>', '- **Foo bar**: Value'],
  ['<dl><dt>Foo<template>:</template></dt><dd>Value</dd></dl>', '- **Foo**: Value'],
  ['<dl><dt>List<<strong>T</strong>></dt><dd>Value</dd></dl>', '- **List\\<T>**: Value'],
  ['<dl><dt>&am<b>p;</b></dt><dd>Value</dd></dl>', '- **\\&amp;**: Value'],
  ['<dl><dt>A&col<b>on;</b></dt><dd>Value</dd></dl>', '- **A\\&colon;**: Value'],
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
  it.each([
    ['<template><span><![CDATA[secret]]></span></template>B', '- **A**: B'],
    ['one<![CDATA[two]]>three', '- **A**: one[two]three'],
    ['before<![CDATA[ x &amp; y   z ]]>after', '- **A**: before[ x &amp; y   z ]after'],
  ])('preserves the visibility, position and literal content of %s', async (body, expected) => {
    const html = `<dl><dt>A</dt><dd>${body}</dd></dl>`
    const opts = { plugins: { tagOverrides: { dl, '#cdata-section': { enter: '[', exit: ']' } } } }
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  })

  it('ignores discarded script text in the group budget', async () => {
    const script = 'x'.repeat(1024 * 1024 + 1)
    const chunks = ['<dl><dt>A</dt><dd><script>', script, '</script>B</dd></dl>']
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(chunks), options)
    expect(engine.htmlToMarkdown(chunks.join(''), options)).toBe('- **A**: B')
    expect((await Array.fromAsync(stream)).join('')).toBe('- **A**: B')
  })

  it('keeps the enclosing blockquote when a paragraph body contains a block', async () => {
    const html = '<blockquote><dl><dt>A</dt><dd><div>B</div></dd></dl><p>After</p></blockquote><p>Outside</p>'
    const rule = { ...dl, tagOverrides: { dt: 'strong', dd: 'p' } }
    const opts = { plugins: { tagOverrides: { dl: rule } } }
    const expected = '> - **A**\n>\n>   B\n>\n> After\n\nOutside'
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  })

  it.each(['template', 'title', 'script', 'style'])('preserves excluded %s children in custom groups', async (name) => {
    const html = `<section><h3>Hi</h3><${name}>secret</${name}></section>`
    const section = { ...faqRules.section, tagOverrides: { h3: 'strong', [name]: 'p' } }
    const opts = { plugins: { tagOverrides: { section } } }
    const expected = engine.htmlToMarkdown(html)
    expect(expected).not.toContain('secret')
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  })

  it('passes original HTML to plugins even for unrelated selectors', async () => {
    const html = `<main>${simple}</main>`
    const expected = engine.htmlToMarkdown(html, { plugins: { filter } })
    const opts = { plugins: { ...options.plugins, filter } }
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  })

  it.each([filteredLabel, '<dl class="skip"><dt>A</dt><dd>secret</dd></dl>', '<dl><dt>X</dt><dd class="omit">secret</dd><dd>public</dd></dl>'])('keeps filtered content out of %s', async (html) => {
    const expected = engine.htmlToMarkdown(html, { plugins: { filter } })
    expect(expected).not.toMatch(/secret|private|hidden/)
    const opts = { plugins: { ...options.plugins, filter } }
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  })

  it.each(examples)('groups %s across arbitrary byte boundaries', async (html, expected) => {
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), options)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })

  it.each([
    '<dl><dt>one</dt><dt>two</dt><dd>value</dd></dl>',
    '<dl><dt>&amp;lt;</dt><dt>two</dt><dd>&amp;lt;</dd></dl>',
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

  it('keeps text after a nested custom list outside its final item', async () => {
    const pairs = { as: 'ul', groupBy: 'key', tagOverrides: { key: 'em', value: { as: 'li', joinSingle: ': ' } } } as const
    const html = '<dl><dt>Outer</dt><dd>Before<pairs><key>X</key><value>Y</value></pairs>After</dd></dl>'
    const opts = { plugins: { tagOverrides: { dl, pairs } } }
    const expected = '- **Outer**\n\n  Before\n  - *X*: Y\n\n  After'
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  })

  it('preserves headings needed for main content isolation', async () => {
    const html = `<p>Before</p>${faq}<footer>After</footer>`
    const expected = engine.htmlToMarkdown(html, { plugins: { isolateMain: true } })
    expect(expected).toContain('Second.')
    const opts = { plugins: { tagOverrides: faqRules, isolateMain: true } }
    expect(engine.htmlToMarkdown(html, opts)).toBe(expected)
    const stream = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
    expect((await Array.fromAsync(stream)).join('')).toBe(expected)
    expect(engine.htmlToMarkdown(`<main>${simple}</main>`, { plugins: { ...options.plugins, isolateMain: true } })).toBe(engine.htmlToMarkdown(simple))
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
  expect(native.htmlToMarkdown(faq, { minimal: true, tagOverrides: faqRules })).toBe(expected)
  expect(groupedJs(faq, { ...withMinimalPreset(), tagOverrides: faqRules })).toBe(expected)
  expect(native.htmlToMarkdown(faq, { minimal: true, isolateMain: false, tagOverrides: faqRules })).toBe(native.htmlToMarkdown(faq, { minimal: true, isolateMain: false }))
})

it('retains the native byte stream BOM policy', async () => {
  const input = () => ReadableStream.from(bytes('\uFEFF<h1>Title</h1>'))
  const converted = await Array.fromAsync(native.streamHtmlToMarkdown(input(), { tagOverrides: { dl } }))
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
  expect(native.htmlToMarkdown(html, opts)).toBe(expected)
  const stream = native.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), opts)
  expect((await Array.fromAsync(stream)).join('')).toBe(expected)
  expect(native.htmlToMarkdown(html, { ...opts, filter: false })).toContain('Hidden')
})

it('uses JSON tag overrides directly in WASM and streams', async () => {
  await wasm.default({ module_or_path: readFileSync(new URL('../../../wasm/mdream_edge_bg.wasm', import.meta.url)) })
  const tagOverrides = JSON.parse(JSON.stringify({ dl }))
  for (const [html, expected] of examples) {
    expect(wasm.htmlToMarkdown(html, { tagOverrides })).toBe(expected)
    const stream = new wasm.MarkdownStream({ tagOverrides })
    let result = ''
    for (const char of html)
      result += stream.processChunk(char)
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
    expect(wasm.htmlToMarkdown(html, options)).toBe(expected)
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
    const expected = engine.htmlToMarkdown(html, { plugins: { filter: opts.plugins.filter } })
    expect(expected).not.toContain('Secret')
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

  it('extracts the original elements by class', () => {
    const html = '<dl><dt class="term">Name</dt><dd>Definition</dd></dl>'
    const terms: string[] = []
    const output = engine.htmlToMarkdown(html, { plugins: { ...options.plugins, extraction: {
      '.term': node => terms.push(node.tagName),
    } } })
    expect(output).toBe(engine.htmlToMarkdown(html))
    expect(terms).toEqual(['dt'])
  })

  it.each([
    ['li', '- **A**\n  - B\n  - C'],
    ['ul', '- **A**\n  - B\n  - C'],
    ['strong', '- **A**\n  - B\n  - C'],
  ])('keeps built-in rendering for generated %s tags', async (tag, expected) => {
    const html = '<dl><dt>A</dt><dd>B</dd><dd>C</dd></dl>'
    const plugins = { tagOverrides: { dl, [tag]: { enter: '* ', exit: '!' } } }
    expect(engine.htmlToMarkdown(html, { plugins })).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), { plugins })
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })

  it.each([
    ['<dl><dt>A</dt><dd><ol><!--c--><script>1</script><li>x</li><li>y</li></ol></dd></dl>', '- **A**\n  1. x\n  2. y'],
    ['<dl><dt>A</dt><dd><ol>t<li>x</li><li>y</li></ol></dd></dl>', '- **A** t\n  1. x\n  2. y'],
  ])('numbers source items by their list position in %s', async (html, expected) => {
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from(bytes(html)), options)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })

  it('keeps source numbering when a container falls back', () => {
    const html = '<dl><dd><ol><script>1</script><li>x</li><li>y</li></ol></dd></dl>'
    expect(engine.htmlToMarkdown(html, options)).toBe(engine.htmlToMarkdown(html))
  })

  it('measures attributes in UTF-8 bytes', () => {
    const html = `<dl><dt>A</dt><dd><a href="${'é'.repeat(600000)}">B</a></dd></dl>`
    expect(engine.htmlToMarkdown(html, options)).toBe(engine.htmlToMarkdown(html))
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
  it('still groups a following list after a large unrelated attribute', async () => {
    const head = '<div data-test="'
    const attribute = '🌱'.repeat(262144)
    const tail = `">test</div>${simple}`
    const html = head + attribute + tail
    const expected = 'test\n\n- **HTML**: Language'
    expect(engine.htmlToMarkdown(html, options)).toBe(expected)
    const chunks = engine.streamHtmlToMarkdown(ReadableStream.from([head, attribute, tail]), options)
    expect((await Array.fromAsync(chunks)).join('')).toBe(expected)
  })
})
