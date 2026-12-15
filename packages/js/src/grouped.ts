import type { Overrides } from './grouping'
import type { MdreamOptions, SplitterOptions, TagOverride } from './types'
import { groupedRanges } from './grouped-ranges'
import { createGrouping } from './grouping'
import { htmlToMarkdown as convert, streamHtmlToMarkdown as stream } from './index'
import { resolvePlugins } from './pluggable/plugin'
import { htmlToMarkdownSplitChunks as split } from './splitter'

export { definitionList, type GroupedList } from './grouped-list'

export interface GroupedOptions extends Omit<MdreamOptions, 'tagOverrides'> {
  tagOverrides?: Overrides
}

/** Transform HTML for other consumers, including the WASM converter. Flush with feed('', true). */
export function createHtmlGrouper(overrides: Overrides, selectors: string[] = []) {
  return createGrouping(overrides, selectors) ?? ((html: string) => html)
}

function prepare({ tagOverrides, ...options }: GroupedOptions, ranges?: [number, number][]) {
  const plugins = resolvePlugins(options.plugins)
  const selectors = plugins.flatMap(plugin =>
    'sourceSelectors' in plugin && typeof plugin.sourceSelectors === 'function' ? plugin.sourceSelectors() : [])
  const feed = tagOverrides && createGrouping(tagOverrides, selectors, ranges)
  const ordinary: Record<string, string | TagOverride> = Object.create(null)
  for (const [name, rule] of Object.entries(tagOverrides ?? {})) {
    if (typeof rule === 'string' || !('groupBy' in rule))
      ordinary[name] = rule
  }
  return { feed, options: { ...options, plugins, tagOverrides: Object.keys(ordinary).length ? ordinary : undefined } }
}

export function htmlToMarkdown(html: string, options: GroupedOptions = {}): string {
  const prepared = prepare(options)
  return convert(prepared.feed?.(html, true) ?? html, prepared.options)
}

export async function* streamHtmlToMarkdown(input: ReadableStream<Uint8Array | string> | null, options: GroupedOptions = {}) {
  const { feed, options: plain } = prepare(options)
  if (!input || !feed) {
    yield* stream(input, plain)
    return
  }
  const decoder = new TextDecoder('utf-8', { ignoreBOM: true })
  const reader = input.getReader()
  try {
    // Read only on demand so early return releases the caller's original stream.
    const grouped = new ReadableStream<string>({
      async pull(controller) {
        while (true) {
          const { value, done } = await reader.read()
          if (done) {
            controller.enqueue(feed(decoder.decode(), true))
            controller.close()
            return
          }
          if (value === '')
            continue
          const text = typeof value === 'string' ? decoder.decode() + value : decoder.decode(value, { stream: true })
          const result = feed(text)
          if (result) {
            controller.enqueue(result)
            return
          }
        }
      },
    }, { highWaterMark: 0 })
    yield* stream(grouped, plain)
  }
  finally {
    reader.releaseLock()
  }
}

export function htmlToMarkdownSplitChunks(html: string, options: Omit<SplitterOptions, 'tagOverrides'> & GroupedOptions = {}) {
  const ranges: [number, number][] = []
  const prepared = prepare(options, options.returnEachLine ? undefined : ranges)
  const plain = { ...prepared.options, [groupedRanges]: ranges }
  return split(prepared.feed?.(html, true) ?? html, plain)
}
