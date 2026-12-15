import type { OutputPosition, OutputPositions } from './output-positions'
import type { ParseState } from './parse'
import type { ElementNode, NodeEvent } from './types'
import { ELEMENT_NODE, NodeEventEnter, NodeEventExit, TAG_LI } from './const'
import { parseHtmlStream } from './parse'

type Handler = (event: NodeEvent) => void
interface Region { start: number, end: number }
export type GroupTracker = ReturnType<typeof trackGroups>

/** Track only generated items. Ordinary lists still update section headings. */
export function trackGroups(ranges: [number, number][]) {
  const items: { start: OutputPosition, end: OutputPosition }[] = []
  function parse(html: string, state: ParseState, handle: Handler, render: Handler, positions: OutputPositions) {
    let depth = 0
    let item: OutputPosition | undefined
    function grouped(event: NodeEvent) {
      if (event.node.type === ELEMENT_NODE && (event.node as ElementNode).tagId === TAG_LI) {
        if (event.type === NodeEventEnter && depth++ === 0)
          item = positions.capture()
        if (event.type === NodeEventExit && --depth === 0 && item) {
          items.push({ start: item, end: positions.capture() })
          item = undefined
        }
      }
      if (depth)
        render(event)
      else
        handle(event)
    }
    let at = 0
    let pending = ''
    for (const [start, end] of ranges) {
      pending = parseHtmlStream(pending + html.slice(at, start), state, handle)
      pending = parseHtmlStream(pending + html.slice(start, end), state, grouped)
      at = end
    }
    return parseHtmlStream(pending + html.slice(at), state, handle)
  }

  // A fence can enclose several items or cross a boundary. Merge before choosing any cut.
  function finish(fences: Region[], offsetOf: (position: OutputPosition) => number, markdown: string, contentStart: (text: string, start: number, end: number) => number) {
    if (!items.length)
      return
    const spans = items.map((item) => {
      const end = offsetOf(item.end)
      return { start: contentStart(markdown, offsetOf(item.start), end), end }
    })
    if (!fences.length)
      return spans
    const merged: Region[] = []
    for (const span of [...spans, ...fences].sort((a, b) => a.start - b.start)) {
      const last = merged.at(-1)
      if (last && span.start < last.end)
        last.end = Math.max(last.end, span.end)
      else
        merged.push(span)
    }
    return merged
  }
  return { parse, finish }
}
