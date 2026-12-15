import type { ParseState } from './parse'
import type { EngineOptions, NodeEvent, TagHandler, TransformPlugin } from './types'
import { createGrouping } from './grouping'
import { createMarkdownProcessor } from './markdown-processor'
import { createMarkdownDrain } from './markdown-stream'
import { commitPlainTextPrefix, finalizeParse, parseHtmlStream } from './parse'
import { endPlugins, processPluginsForEvent } from './plugin-processor'
import { tagHandlers } from './tags'

/**
 * Creates a markdown stream from an HTML stream
 * @param htmlStream - ReadableStream of HTML content (as Uint8Array or string)
 * @param options - Configuration options for conversion
 * @param resolvedPlugins - Pre-resolved plugin instances
 * @param tagOverrideHandlers - Tag override handlers from declarative config
 * @returns An async generator yielding markdown chunks
 */
export async function* streamHtmlToMarkdown(
  htmlStream: ReadableStream<Uint8Array | string> | null,
  options: EngineOptions = {},
  resolvedPlugins: TransformPlugin[] = [],
  tagOverrideHandlers?: Map<string, TagHandler>,
): AsyncIterable<string> {
  if (!htmlStream) {
    throw new Error('Invalid HTML stream provided')
  }
  const group = options.tagOverrides && createGrouping(options.tagOverrides, resolvedPlugins)
  const decoder = new TextDecoder('utf-8', { ignoreBOM: true })
  const reader = htmlStream.getReader()

  const processor = createMarkdownProcessor(options, context => createMarkdownDrain(context, resolvedPlugins.length > 0))
  const parseState: ParseState = {
    depthMap: processor.state.depthMap,
    depth: 0,
    resolvedPlugins,
    tagHandlers,
    tagOverrideHandlers,
    plainText: false,
    urlBaseTarget: processor.state,
    discardExcludedText: resolvedPlugins.length === 0,
  }
  const handleEvent: (event: NodeEvent) => void = resolvedPlugins.length
    ? event => processPluginsForEvent(event, resolvedPlugins, processor.state, processor.processEvent, processor.skipEvent)
    : processor.processEvent

  const incrementalPlainText = resolvedPlugins.length === 0 && !options.wrapWidth && !tagOverrideHandlers?.size
  let remainingHtml = ''

  try {
    while (true) {
      const { done, value } = await reader.read()

      if (done) {
        break
      }

      // An empty string does not end a pending UTF-8 byte sequence.
      if (value === '')
        continue

      // Process the HTML chunk
      const decoded = typeof value === 'string'
        ? decoder.decode() + value
        : decoder.decode(value, { stream: true })
      const htmlContent = remainingHtml + (group ? group(decoded) : decoded)

      remainingHtml = parseHtmlStream(htmlContent, parseState, handleEvent)
      if (incrementalPlainText)
        remainingHtml = commitPlainTextPrefix(remainingHtml, parseState, handleEvent)

      const chunk = processor.getMarkdownChunk()
      if (chunk) {
        yield chunk
      }
    }
    // Process any remaining HTML, then commit trailing text and close any
    // elements left open at end of input.
    const decoderTail = decoder.decode()
    const finalHtml = remainingHtml + (group ? group(decoderTail, true) : decoderTail)
    const leftover = finalHtml
      ? parseHtmlStream(finalHtml, parseState, handleEvent)
      : ''
    finalizeParse(leftover, parseState, handleEvent)
    endPlugins(resolvedPlugins, processor.state)

    // Emit any final content
    const finalChunk = processor.getMarkdownChunk(true)
    if (finalChunk) {
      yield finalChunk
    }
  }
  finally {
    reader.releaseLock()
  }
}
