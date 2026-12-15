import type { Overrides } from './grouping'
import type { MdreamOptions, SplitterOptions, TagOverride } from './types'
import { groupedRanges } from './grouped-ranges'
import { trackGroups } from './grouped-splitter'
import { groupedStream } from './grouped-stream'
import { prepareGroups } from './grouping'
import { htmlToMarkdown as convert, streamHtmlToMarkdown as stream } from './index'
import { htmlToMarkdownSplitChunks as split } from './splitter'

export { definitionList, type GroupedList } from './grouped-list'
export { createHtmlGrouper } from './grouping'

export interface GroupedOptions extends Omit<MdreamOptions, 'tagOverrides'> {
  tagOverrides?: Overrides
}

function prepare({ tagOverrides, ...options }: GroupedOptions, ranges?: [number, number][]) {
  const prepared = prepareGroups<TagOverride>(tagOverrides, !options.plugins?.length, ranges)
  return { feed: prepared.feed, options: { ...options, tagOverrides: prepared.tagOverrides } }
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
  const source = prepared.feed?.(html, true) ?? html
  const plain = ranges.length ? { ...prepared.options, [groupedRanges]: trackGroups(ranges) } : prepared.options
  return split(source, plain)
}
