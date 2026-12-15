import type { GroupedList } from '../../js/src/grouped-list'
import type { MdreamOptions, TagOverride } from './index.js'
import { groupedStream } from '../../js/src/grouped-stream'
import { isolationBoundaries, prepareGroups } from '../../js/src/grouping'
import { htmlToMarkdown as convert, streamHtmlToMarkdown as stream } from './index.js'
import { resolveOptions } from './resolve-options.js'

export { definitionList, type GroupedList } from '../../js/src/grouped-list'

export interface GroupedOptions extends Omit<MdreamOptions, 'tagOverrides'> {
  tagOverrides?: Record<string, TagOverride | GroupedList | string>
}

function prepare({ tagOverrides, ...options }: GroupedOptions) {
  const { minimal, isolateMain, filter: configured } = options
  const plugins = resolveOptions({ minimal, isolateMain, filter: configured }).napiOpts.plugins
  const filter = plugins?.filter
  const selectors = [...filter?.include ?? [], ...filter?.exclude ?? [], ...Object.keys(options.extraction ?? {})]
  if (plugins?.isolateMain)
    selectors.push(isolationBoundaries)
  // A visible separator already belongs to the included subtree.
  const inherited = filter?.processChildren === false ? filter : { exclude: filter?.exclude }
  const filterLabel = filter && ((html: string) => convert(html, { filter: inherited }))
  const prepared = prepareGroups<TagOverride>(tagOverrides, selectors, undefined, filterLabel)
  return {
    feed: options.format && options.format !== 'markdown' ? undefined : prepared.feed,
    options: { ...options, tagOverrides: prepared.tagOverrides },
  }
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
