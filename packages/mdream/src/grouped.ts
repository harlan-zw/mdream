import type { TagOverrideNapi } from '../napi/index.js'
import type { GroupedList } from './grouped-list.js'
import type { MdreamOptions, TagOverride } from './index.js'
import { checkGroup } from './grouped-list.js'
import { htmlToMarkdown as convert, streamHtmlToMarkdown as stream } from './index.js'

export { definitionList, type GroupedList } from './grouped-list.js'

export interface GroupedOptions extends Omit<MdreamOptions, 'tagOverrides'> {
  tagOverrides?: Record<string, TagOverride | GroupedList | string>
}

function prepare({ tagOverrides, ...options }: GroupedOptions): MdreamOptions {
  if (!tagOverrides)
    return options
  const overrides: Record<string, TagOverrideNapi | string> = Object.create(null)
  for (const [tag, value] of Object.entries(tagOverrides)) {
    if (typeof value === 'string' || !('groupBy' in value)) {
      overrides[tag] = value
      continue
    }
    checkGroup(value)
    const children = Object.fromEntries(Object.entries(value.tagOverrides).map(([key, child]) => [
      key,
      typeof child === 'string' ? { target: child } : { target: child.as, joinSingle: child.joinSingle },
    ]))
    overrides[tag] = { group: { ordered: value.as === 'ol', groupBy: value.groupBy, children } }
  }
  return { ...options, tagOverrides: overrides }
}

export function htmlToMarkdown(html: string, options: GroupedOptions = {}): string {
  return convert(html, prepare(options))
}

export async function* streamHtmlToMarkdown(input: ReadableStream<Uint8Array | string> | null, options: GroupedOptions = {}) {
  yield* stream(input, prepare(options))
}
