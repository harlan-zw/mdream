import type { GroupedList } from './grouped-list'
import type { OutputPositions } from './output-positions'

/**
 * Conversion state that each plugin hook receives. The converter owns it:
 * read it in a hook, and keep plugin data on `node.context` or in the plugin.
 */
export interface PluginState {
  /** Options passed to the converter. */
  readonly options: Readonly<EngineOptions>
  /** Output that the running converter writes. */
  readonly outputFormat: OutputFormat
  /** Nesting depth of the current node. It is 0 before the first node. */
  readonly depth: number
}

/** Composable JavaScript conversion plugin. */
export interface TransformPlugin {
  /**
   * Whether a flattened element starts an output-excluded subtree.
   * @internal
   */
  excludesOverflowSubtree?: (node: ElementNode) => boolean

  /**
   * Process a node before it's handled by the parser
   */
  beforeNodeProcess?: (event: NodeEvent, state: PluginState) => undefined | void | { skip: boolean }

  /**
   * Hook that runs when entering a node
   * @returns String to add to the output, or PluginHookResult with content
   */
  onNodeEnter?: (node: ElementNode, state: PluginState) => string | undefined | void

  /**
   * Hook that runs when exiting a node
   */
  onNodeExit?: (node: ElementNode, state: PluginState) => string | undefined | void

  /**
   * Process attributes for a node
   */
  processAttributes?: (node: ElementNode, state: PluginState) => void

  /**
   * Process a text node before it's added to the output
   * @returns Result with content and skip flag, or undefined for no transformation
   */
  processTextNode?: (
    node: TextNode,
    state: PluginState,
  ) => { content: string, skip: boolean } | undefined

  /**
   * Runs once after the whole document is converted, including for streams.
   */
  onDocumentEnd?: (state: PluginState) => void
}

/**
 * Creates fresh hooks for one conversion. Use it for a plugin that keeps
 * per-document state, so a reused or concurrent plugin never shares that state.
 */
export type PluginSetup = () => TransformPlugin

/** Hooks shared by every conversion, or a setup that creates them per conversion. */
export type Plugin = TransformPlugin | PluginSetup
export type OutputFormat = 'markdown' | 'text' | 'html'

/**
 * Declarative tag override configuration.
 * When a string value is provided, it acts as an alias (e.g. `{ "x-heading": "h2" }`).
 */
export interface TagOverride {
  enter?: string
  exit?: string
  spacing?: [number, number]
  isInline?: boolean
  isSelfClosing?: boolean
  collapsesInnerWhiteSpace?: boolean
}

/** Cleanup rules. */
export interface CleanOptions {
  /** Strip tracking query parameters (utm_*, fbclid, gclid, etc.) from URLs */
  urls?: boolean
  /** Strip fragment-only links that don't match any heading in the output */
  fragments?: boolean
  /** Strip links with meaningless hrefs (#, javascript:void(0)) → plain text */
  emptyLinks?: boolean
  /** Strip links where text equals URL: [https://x.com](https://x.com) → https://x.com */
  redundantLinks?: boolean
  /** Strip self-referencing heading anchors: ## [Title](#title) → ## Title */
  selfLinkHeadings?: boolean
  /** Drop images with missing, empty, or whitespace-only alt text */
  emptyImages?: boolean
  /** Drop links that produce no visible text: [](url) → nothing */
  emptyLinkText?: boolean
}

/** Converter state a `CleanPass` reads and rewrites. */
export interface CleanTarget {
  /** Markdown written so far, one entry per write. */
  buffer: string[]
  /** Open element count per tag id. */
  depthMap: Uint16Array
  /** The last buffer entry the converter wrote. */
  lastContentCache?: string
  /** Buffer length right after an empty marker pair was dropped. */
  droppedPairAt?: number
  options?: EngineOptions
  /** @internal */
  outputPositions?: OutputPositions
}

/**
 * Cleanup for one conversion. The converter calls these hooks; they rewrite
 * links after the converter writes them.
 */
export interface CleanPass {
  /** Output waits for the whole document, because `fragments` needs every heading. */
  holdsOutput: boolean
  /**
   * An element's enter output starts at `outputStart` in the buffer.
   * `closer` is the emphasis closer pending before the event, or 0.
   */
  enter: (element: ElementNode, outputStart: number, closer?: number) => void
  /** An element exits; called before its exit output. */
  exit: (element: ElementNode) => void
  /** Rewrite the closing anchor to its text and skip its close. Returns true when it did. */
  unwrap: (element: ElementNode) => boolean
  /**
   * An element wrote its exit output `close` at `outputStart`.
   * `closer` is the emphasis closer pending before the event, or 0.
   */
  closed: (element: ElementNode, outputStart: number, close: string, closer?: number) => void
  /** The earliest buffer index a later hook may rewrite, or Infinity. */
  held: () => number
  /** Apply the rules that need the whole document to the trimmed Markdown so far. */
  finish: (markdown: string) => CleanView
}

/** Markdown a `CleanPass` finished, with optional source position mapping. */
export interface CleanView {
  markdown: string
  /**
   * Map a raw Markdown offset through this view's removal runs.
   * @internal
   */
  mapPosition?: (position: number) => number
}

/**
 * Cleanup rules and the pass that applies them.
 * Create one with `clean()` from `@mdream/js/clean`.
 */
export interface Cleaner extends CleanOptions {
  /** Start cleanup for one conversion. Returns nothing when no rule rewrites links. */
  apply: (target: CleanTarget) => CleanPass | undefined
  /** Rewrite a resolved link or image URL. Set when `urls` is on. */
  url?: (url: string) => string
}

/** Core conversion options. */
export interface EngineOptions {
  /**
   * Origin URL for resolving relative image paths and internal links.
   */
  origin?: string

  /** Declarative tag behavior overrides. */
  tagOverrides?: Record<string, TagOverride | GroupedList | string>

  /**
   * Clean up the markdown output. Pass `true` for all cleanup or an object
   * to enable specific features. The rules apply to the link and image nodes
   * as they convert; `fragments` also needs `apply` from a `Cleaner`.
   */
  clean?: boolean | CleanOptions

  /**
   * Hard-wrap prose at this many characters, breaking on word boundaries.
   * Applied inline during conversion (zero-cost when unset). Code blocks
   * (`<pre>`/`<code>`), tables, and headings are never wrapped. `0` disables
   * wrapping.
   */
  wrapWidth?: number

}

// Standard DOM node types
export { ELEMENT_NODE, TEXT_NODE } from './const'

// Element nodes represent HTML tags with attributes
export interface ElementNode extends Node {
  /** Element tag name (for ELEMENT_NODE) */
  name: string
  /** HTML attributes (for ELEMENT_NODE) */
  attributes: Record<string, string>
  /** Custom data added by plugins */
  context?: PluginContext
  /** ID of the tag for fast handler lookup */
  tagId?: number
  /** Map of tag names to their nesting count */
  depthMap: Uint16Array
  /** Plugin outputs collected during processing */
  pluginOutput?: string[]
  /** Whether this element's enter event wrote an inline wrapper. */
  hasEnterOutput?: boolean
}

export interface TextNode extends Node {
  /** Text content (for TEXT_NODE) */
  value: string
  /** Markdown delimiters generated by a plugin around this literal text. */
  generatedMarkdown?: {
    prefix: string
    suffix: string
  }
  /** Custom data added by plugins */
  context?: PluginContext
  /** Follows an end tag that closed nothing, so it gets no separator. */
  joinsPrevious?: boolean
  /**
   * Whitespace that opens an inline element, other than one with a literal
   * `tagOverrides` opener. While it stays whitespace it is placed as a word
   * separator, and is not written as text.
   */
  leadingBlank?: boolean
  /**
   * First text with no block ancestor: it drops its leading whitespace when
   * the output is at the start of a line.
   */
  trimsAtLineStart?: boolean
  /**
   * How many whitespace characters lead the text in the source. Whitespace
   * decoded from a character reference is content and is not counted.
   */
  sourceLead?: number
}

/**
 * Base DOM node interface
 * Optimized for streaming HTML parsing with minimal memory footprint
 */
export interface Node {
  /** Node type (ELEMENT_NODE or TEXT_NODE) */
  type: number

  /** Current nesting depth in the DOM tree */
  depth: number

  /** Node exclusion and filtering now handled by plugins */

  /** Index of this node within its parent's children */
  index: number

  /** Current walk index for child traversal during streaming */
  currentWalkIndex?: number

  /** Child-content counter used by whitespace and empty-link handling */
  childTextNodeIndex?: number

  /** Whether node contains whitespace - used for whitespace optimization */
  containsWhitespace?: boolean

  /** Whether this node belongs to an inert subtree and should not render */
  excludedFromMarkdown?: boolean

  /** Cached reference to tag handler for performance */
  tagHandler?: TagHandler

  /** Parent node */
  parent?: ElementNode | null // parent will always be an element or null

  /** Custom data added by plugins */
  context?: PluginContext
}

/**
 * State interface for HTML parsing and processing
 * Contains parsing state that's maintained during HTML traversal
 * @internal
 */
export interface MdreamProcessingState {
  /** Map of tag names to their current nesting depth - uses TypedArray for performance */
  depthMap: Uint16Array

  /** Current overall nesting depth */
  depth: number

  /** Currently processing element node */
  currentNode?: ElementNode | null

  /** Node filtering and exclusion is now handled by plugins */

  /** Whether current content contains HTML entities that need decoding */
  hasEncodedHtmlEntity?: boolean

  /** Whether the last processed character was whitespace - for collapsing whitespace */
  lastCharWasWhitespace?: boolean

  /** Whether the last processed buffer has whitespace - optimization flag */
  textBufferContainsWhitespace?: boolean

  /** Whether the last processed buffer contains non-whitespace characters */
  textBufferContainsNonWhitespace?: boolean

  /** Whether a tag was just closed - affects whitespace handling */
  justClosedTag?: boolean

  /** Whether the next text node is the first in its element - for whitespace trimming */
  isFirstTextInElement?: boolean

  /** Reference to the last processed text node - for context tracking */
  lastTextNode?: Node

  /** Resolved plugin instances for efficient iteration */
  resolvedPlugins?: TransformPlugin[]

  /** Configuration options for conversion */
  options?: EngineOptions
}

/**
 * Writable converter state. Plugin hooks see it as `PluginState`; tag
 * handlers and the built-in plugins that write output read the rest.
 * @internal
 */
export interface MdreamRuntimeState extends Partial<MdreamProcessingState>, PluginState {
  /** @internal */
  outputPositions?: OutputPositions
  /** The element whose built-in output opened a code context. */
  codeText?: { owner: ElementNode, kind: 'span' | 'raw' }
  /** Active output format for format-aware plugins. */
  outputFormat: OutputFormat

  /** Nesting depth of the current node. */
  depth: number

  /** Number of newlines at end of most recent output */
  lastNewLines?: number

  /** Configuration options for conversion */
  options: EngineOptions

  /** Table processing state - specialized for Markdown tables */
  tableRenderedTable?: boolean
  tableCurrentRowCells?: number
  /** A built-in row waits for its first cell before writing its opener. */
  tableRowOpenerPending?: boolean
  tableColumnAlignments?: string[]
  /** See MarkdownState for semantics. */
  tableHeaderCells?: number

  /** Resolved plugin instances for efficient iteration */
  resolvedPlugins?: TransformPlugin[]

  /** Content buffer for markdown output */
  buffer: string[]

  /** Performance cache for last content to avoid iteration */
  lastContentCache?: string
  /** Buffer length right after an empty marker pair was dropped. */
  droppedPairAt?: number

  /**
   * A separator was just written on its own, so the next text does not start
   * the run the redundant-title check compares.
   */
  separatorPending?: boolean
  /** The cached run follows such a separator, whether or not a drain took it. */
  cacheFollowsSeparator?: boolean

  /** Reference to the last processed node */
  lastNode?: Node

  context?: PluginContext

  /**
   * Cumulative indent for list-item continuation. Grows by each ancestor
   * `<li>`'s marker width (`"- "` = 2, `"N. "` = digits(N) + 2) so continuation
   * content lands in the CommonMark content column. Managed by the processor.
   */
  listIndent?: string
  listIndentWidths?: number[]

  /**
   * <pre> fenced-code deferral (issue #97). See MarkdownState for semantics.
   */
  preFencePending?: boolean
  preFencePendingDepth?: number
  preFenceLang?: string
  preFenceOwnerDepth?: number
  /** A fence may be misread by a parser; see MarkdownState. */
  fencesUnreliable?: boolean
  /** Element whose enter opened the deferred <pre> fence. */
  preFenceOpener?: ElementNode
  /** Open fenced block, whose opener is the fragment at this index. */
  codeFence?: { fragment: number }
  /** Number of default blockquotes currently buffered for line prefixing. */
  bufferedBlockquoteDepth?: number
  /** Fragments the buffered blockquotes' content starts at, innermost last. */
  blockquotes?: ReadonlyArray<{ readonly fragment: number }>
  /** Content-column prefix deferred after a list item rule. */
  listRulePending?: string
  /**
   * Marker character codes of each open `<ul>`/`<ol>`, innermost last, packed
   * as `LIST_SELECTED_MASK` and `LIST_WRITTEN_SHIFT` describe.
   */
  listMarkers?: number[]
  /** The latest item marker is `*`, where a rule on its line reads `* ***`. */
  lastItemStar?: boolean
  /** Whether output should omit Markdown/HTML markup */
  plainText?: boolean
  /**
   * A `<div>`'s heading-marker check, kept with the entries the walk ends and
   * stops in so divs that leave the line unchanged don't redo it.
   * @internal
   */
  markerLine?: MarkerLineMemo
}

/**
 * A `<div>`'s heading-marker answer with the entries the check ended and
 * stopped in. `noteBufferRewrite` drops it whenever output at or before
 * `index` is rewritten.
 * @internal
 */
export interface MarkerLineMemo {
  index: number
  entry: string
  stop: number
  stopEntry: string
  opens: boolean
}

type NodeEventEnter = 0
type NodeEventExit = 1

/**
 * Node event for DOM traversal
 * Used in the event-based traversal system for streaming processing
 */
export interface NodeEvent {
  /** Event type - enter (start tag) or exit (end tag) */
  type: NodeEventEnter | NodeEventExit

  /** The node being processed */
  node: Node
}

/**
 * Handler context for markdown conversion
 * Passed to tag handler functions for converting specific elements
 */
export interface HandlerContext {
  /** Current node being processed */
  node: ElementNode

  /** Parent node (if any) */
  parent?: ElementNode

  /** Runtime state */
  state: MdreamRuntimeState
}

/** Internal serializer lifecycle emitted only by built-in GFM handlers. */
export type GfmAction
  = | { _tag: 'BlockquoteEnter', output?: string }
    | { _tag: 'BlockquoteExit' }
    | { _tag: 'PreEnter', language: string }
    | { _tag: 'PreExit' }
    | { _tag: 'CodeSpanEnter', readonly output: string }
    | { _tag: 'CodeSpanExit' }
    | { _tag: 'CodeFenceEnter', language: string, output: string }

type TagHandlerResult = string | GfmAction | undefined | void

/**
 * Tag handler interface for HTML elements
 * Used by plugins to extend or customize tag handling
 */
export interface TagHandler {
  enter?: (context: HandlerContext) => TagHandlerResult
  exit?: (context: HandlerContext) => TagHandlerResult
  isSelfClosing?: boolean
  isNonNesting?: boolean
  collapsesInnerWhiteSpace?: boolean
  isInline?: boolean

  // Newline configuration: [enterNewlines, exitNewlines]
  // Number of newlines to add before/after the tag
  spacing?: readonly [number, number]
  excludesTextNodes?: boolean
  /**
   * When true, the `enter` string is emitted verbatim without synthesizing a
   * separating space before it. Set for user-supplied tagOverride enter
   * strings so markers like `^`/`~` attach to adjacent content (issue #93).
   */
  literalEnter?: boolean
  /** Whether a declarative literal enter starts with an ATX heading prefix. */
  literalEnterHeading?: boolean
  /** When true, the `exit` string is a user-supplied tagOverride, exempt from empty-pair cleanup. */
  literalExit?: boolean
  /** Whether a declarative literal exit string writes output. */
  literalExitHasOutput?: boolean
  /**
   * Built-in tag id used by declarative string aliases.
   * @internal
   */
  aliasTagId?: number
}

// Plugin-specific context interfaces
export interface TailwindContext {
  hidden?: boolean
  prefix?: string
  suffix?: string
}

export interface PluginContext {
  // Tailwind plugin data
  tailwind?: TailwindContext
  // Allow additional plugin-specific data
  [key: string]: unknown
}

/** Top-level options for the mdream JavaScript engine. */
export interface MdreamOptions extends Omit<EngineOptions, 'clean'> {
  /**
   * Cleanup rules from `clean()` in `@mdream/js/clean`. Import it only when
   * you use it, so the cleanup pass stays out of other bundles.
   */
  clean?: Cleaner
  /** Explicit plugins, applied in array order. */
  plugins?: Plugin[]
}

/**
 * Markdown chunk with content and metadata
 * Compatible with LangChain Document structure
 */
export interface MarkdownChunk {
  /** The markdown content of the chunk */
  content: string
  /** Metadata extracted during chunking */
  metadata: {
    /** Header hierarchy at this chunk position */
    headers?: Record<string, string>
    /** Code block language if chunk is/contains code */
    code?: string
    /** Line number range in original document */
    loc?: {
      lines: {
        from: number
        to: number
      }
    }
  }
}

/**
 * Options for HTML to Markdown chunking
 * Extends EngineOptions with chunking-specific settings
 */
export interface SplitterOptions extends MdreamOptions {
  /**
   * Heading levels that start a new chunk, from 1 (`<h1>`) to 6 (`<h6>`).
   * @example [1, 2]
   * @default [2, 3, 4, 5, 6]
   */
  headersToSplitOn?: (1 | 2 | 3 | 4 | 5 | 6)[]

  /**
   * Return each line as individual chunk
   * @default false
   */
  returnEachLine?: boolean

  /**
   * Strip headers from chunk content
   * @default true
   */
  stripHeaders?: boolean

  /**
   * Maximum chunk size
   * @default 1000
   */
  chunkSize?: number

  /**
   * Overlap between chunks for context preservation
   * @default 200
   */
  chunkOverlap?: number

  /**
   * Function to measure chunk length (default: character count)
   * Can be replaced with token counter for LLM applications
   * @default (text) => text.length
   */
  lengthFunction?: (text: string) => number

  /**
   * Keep separators in the split chunks
   * @default false
   */
  keepSeparator?: boolean
}
