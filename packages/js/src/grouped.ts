import type { Overrides } from './grouping'
import type { MdreamOptions, SplitterOptions, TagOverride } from './types'
import { groupedRanges } from './grouped-ranges'
import { groupedStream } from './grouped-stream'
import { createGrouping, prepareGroups } from './grouping'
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
  const filters = plugins.filter(plugin => 'sourceSelectors' in plugin && plugin.excludesOverflowSubtree)
  const filterLabel = filters.length ? (html: string) => convert(html, { plugins: filters }) : undefined
  const prepared = prepareGroups<TagOverride>(tagOverrides, selectors, ranges, filterLabel)
  return { feed: prepared.feed, options: { ...options, plugins, tagOverrides: prepared.tagOverrides } }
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
  yield* groupedStream(input, feed, grouped => stream(grouped, plain))
}

export function htmlToMarkdownSplitChunks(html: string, options: Omit<SplitterOptions, 'tagOverrides'> & GroupedOptions = {}) {
  const ranges: [number, number][] = []
  const prepared = prepare(options, options.returnEachLine ? undefined : ranges)
  const plain = { ...prepared.options, [groupedRanges]: ranges }
  return split(prepared.feed?.(html, true) ?? html, plain)
}
