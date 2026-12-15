import type { MdreamNapiResult } from '../napi/index.js'
import type { MdreamOptions } from './index.js'
import type { ResolvedOptions } from './resolve-options.js'
import {
  htmlToMarkdownBytes as _htmlToMarkdownBytes,
  htmlToMarkdownResult as _htmlToMarkdownResult,
  MarkdownStream as _MarkdownStream,
} from '../wasm/mdream_edge.js'
import { convertResult, convertWasm, convertWasmBytes, deliverPluginData } from './convert.js'
import { resolveOptions } from './resolve-options.js'

export { definitionList, type GroupedList } from '../../js/src/grouped-list'
// `mdream/wasm`: the wasm-bindgen build for manual initialization. Await the
// default export `init()` (or call `initSync()`) before converting. The
// conversion exports take `MdreamOptions`, the same as the `mdream` entry.
export type { InitInput, InitOutput, SyncInitInput } from '../wasm/mdream_edge.js'

const engine = { oneShot: _htmlToMarkdownResult, bytes: _htmlToMarkdownBytes, Stream: _MarkdownStream }

export function htmlToMarkdownResult(html: string, options: Partial<MdreamOptions> = {}): MdreamNapiResult {
  return convertResult((text, napiOpts) => convertWasm(text, napiOpts, engine), html, options)
}

export function htmlToMarkdown(html: string, options: Partial<MdreamOptions> = {}): string {
  return htmlToMarkdownResult(html, options).markdown || ''
}

export function htmlToMarkdownBytes(html: Uint8Array, options: Partial<MdreamOptions> = {}): string {
  const resolved = resolveOptions(options)
  if (resolved.frontmatterCallback || resolved.extractionHandlers)
    return htmlToMarkdown(new TextDecoder().decode(html), options)
  return convertWasmBytes(html, resolved.napiOpts, engine)
}

/** Streaming converter. Runs the frontmatter and extraction callbacks in `finish()`. */
export class MarkdownStream extends _MarkdownStream {
  private _callbacks: Pick<ResolvedOptions, 'frontmatterCallback' | 'extractionHandlers'>

  constructor(options: Partial<MdreamOptions> = {}) {
    const resolved = resolveOptions(options)
    super(resolved.napiOpts)
    this._callbacks = resolved
  }

  override finish(): string {
    const markdown = super.finish()
    deliverPluginData(this.takeData(), this._callbacks)
    return markdown
  }
}
export { default, initSync } from '../wasm/mdream_edge.js'
