import type { GroupedList } from '../../js/src/grouped-list'
import type { MdreamOptions, TagOverride } from './index.js'
import { groupedStream } from '../../js/src/grouped-stream'
import { prepareGroups } from '../../js/src/grouping'
import { htmlToMarkdown as convert, streamHtmlToMarkdown as stream } from './index.js'

export { definitionList, type GroupedList } from '../../js/src/grouped-list'

export { createHtmlGrouper } from '../../js/src/grouping'

export interface GroupedOptions extends Omit<MdreamOptions, 'tagOverrides'> {
  tagOverrides?: Record<string, TagOverride | GroupedList | string>
}

function prepare({ tagOverrides, ...options }: GroupedOptions) {
  const enabled = (!options.format || options.format === 'markdown') && !options.minimal
    && !options.filter && !options.isolateMain && !options.extraction && !options.tailwind && !options.frontmatter
  const prepared = prepareGroups<TagOverride>(tagOverrides, enabled)
  return { feed: prepared.feed, options: { ...options, tagOverrides: prepared.tagOverrides } }
}

export function htmlToMarkdown(html: string, options: GroupedOptions = {}): string {
  const prepared = prepare(options)
  return convert(prepared.feed?.(html, true) ?? html, prepared.options)
}

export async function* streamHtmlToMarkdown(input: ReadableStream<Uint8Array | string> | null, options: GroupedOptions = {}) {
  const { feed, options: plain } = prepare(options)
  if (input && feed)
    yield* groupedStream(input, feed, grouped => stream(grouped, plain), new TextDecoder())
  else
    yield* stream(input, plain)
}
