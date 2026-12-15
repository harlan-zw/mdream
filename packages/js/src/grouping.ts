import type { GroupedList } from './grouped-list'
import type { TagOverride } from './types'
import { checkGroup } from './grouped-list'
import { findAttributeEnd } from './libs/query-selector'
import { decodeHTMLEntities } from './utils'

// Keep source offsets until the closing tag. A late invalid child must undo
// the entire group, including any valid nested lists.
interface Element {
  name: string
  start: number
  body: number
  close: number
  end: number
  children: Element[]
}

// No tag tables or scanner state on the default path.
function createTagSets() {
  const voidTags = new Set('area base br col embed hr img input keygen link meta param source track wbr'.split(' '))
  const closesP = new Set('address article aside blockquote center dd details dialog div dl dt fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 header hr li main nav ol p pre section summary table ul'.split(' '))
  const blocks = new Set([...closesP, 'caption', 'hgroup', 'menu', 'tbody', 'td', 'tfoot', 'th', 'thead', 'tr'])
  const opaque = new Set(['script', 'style', 'textarea', 'title', 'iframe', 'xmp', 'plaintext', 'noscript', 'noembed', 'datalist', 'noframes'])
  const excluded = new Set(['td', 'th', 'pre'])
  const paragraphScopes = new Set(['button', 'template', 'html', 'caption', 'td', 'th'])
  return { voidTags, blocks, closesP, opaque, excluded, paragraphScopes }
}

let tags: ReturnType<typeof createTagSets> | undefined
const maxBytes = 1024 * 1024

function style(name: string) {
  return name === 'b' ? 'strong' : name === 'i' ? 'em' : name
}

function inline(element: Element): boolean {
  return !tags!.blocks.has(element.name) && element.children.every(inline)
}

function wrap(tag: string, body: string) {
  return `<${tag}>${body}</${tag}>`
}

type FilterLabel = (html: string) => string

// Main-content isolation needs to see these tags before any remapping.
export const isolationBoundaries = 'head,main,header,footer,h1,h2,h3,h4,h5,h6'

function render(source: string, root: Element, rules: Map<string, GroupedList>, filterLabel?: FilterLabel): string {
  function mapped(el: Element, tag: string, value: string) {
    const attrs = source.slice(el.start + 1 + el.name.length, el.body - 1)
    return `<${tag}${attrs}>${value}</${tag}>`
  }

  const { excluded, opaque } = tags!
  function original(el: Element) {
    return source.slice(el.start, el.end)
  }

  function content(el: Element, emphasis = '', paragraphs = false): string {
    // A generated list would close its paragraph and escape the parent's filters.
    if (el.name === 'p')
      return source.slice(el.body, el.close)
    let at = el.body
    let result = ''
    let run = ''
    for (const child of el.children) {
      run += source.slice(at, child.start)
      at = child.end
      const block = paragraphs && !inline(child)
      if (block) {
        if (run.trim())
          result += wrap('p', run.trim())
        run = ''
      }
      if (excluded.has(child.name) || opaque.has(child.name)) {
        run += original(child)
      }
      else if (rules.has(child.name)) {
        const nested = list(child, rules.get(child.name)!)
        run += nested ?? (block ? wrap('p', original(child)) : original(child))
      }
      // Only flatten bare wrappers. Filters need the original tag and attributes.
      else if (emphasis && style(child.name) === emphasis && child.body === child.start + child.name.length + 2) {
        run += content(child, emphasis)
      }
      else if (child.children.length) {
        run += source.slice(child.start, child.body) + content(child, emphasis) + source.slice(child.close, child.end)
      }
      else {
        run += original(child)
      }
      if (block) {
        result += run
        run = ''
      }
    }
    run += source.slice(at, el.close)
    return result + (paragraphs ? run.trim() ? wrap('p', run.trim()) : '' : run)
  }

  function visible(el: Element): string {
    let at = el.body
    let text = ''
    for (const child of el.children) {
      text += source.slice(at, child.start)
      // Test visibility separately so Markdown delimiters never become part of the suffix.
      if (child.name !== 'script' && child.name !== 'style' && child.close > child.body
        && (!filterLabel || filterLabel(original(child)))) {
        text += visible(child)
      }
      at = child.end
    }
    return text + source.slice(at, el.close)
  }

  function list(el: Element, rule: GroupedList): string | undefined {
    const { groupBy, tagOverrides: children } = rule
    const labelTag = children[groupBy] as string
    const parts = el.children.filter(child => child.name !== '!--')
    let at = el.body
    for (const child of el.children) {
      if (source.slice(at, child.start).trim() || (child.name !== '!--' && !Object.hasOwn(children, child.name)))
        return
      at = child.end
    }
    if (!parts.length || source.slice(at, el.close).trim())
      return
    let items = ''
    for (let i = 0; i < parts.length;) {
      const label = parts[i++]!
      if (label.name !== groupBy || !label.children.every(inline))
        return
      const first = i
      while (i < parts.length && parts[i]!.name !== groupBy)
        i++
      if (i === first)
        return
      const title = content(label, style(labelTag)).trim()
      let item = mapped(label, labelTag, title)
      let bullets = ''
      for (let j = first; j < i; j++) {
        const body = parts[j]!
        const target = children[body.name]!
        if (typeof target !== 'string' && i === first + 1) {
          const block = !body.children.every(inline)
          let value = content(body, '', block).trim()
          if (!block) {
            const sep = target.joinSingle
            const suffix = sep.trimEnd()
            const join = decodeHTMLEntities(visible(label)).trimEnd().endsWith(suffix) ? sep.slice(suffix.length) : sep
            value = join.replaceAll('&', '&amp;').replaceAll('<', '&lt;') + value
          }
          item += body.body - body.start > body.name.length + 2 ? mapped(body, block ? 'div' : 'span', value) : value
        }
        else if (target === 'li' || typeof target !== 'string') {
          bullets += mapped(body, 'li', content(body))
        }
        else {
          if (bullets) {
            item += wrap('ul', bullets)
            bullets = ''
          }
          item += mapped(body, target, content(body))
        }
      }
      items += wrap('li', item + (bullets ? wrap('ul', bullets) : ''))
    }
    return mapped(el, rule.as, items)
  }
  return list(root, rules.get(root.name)!) ?? source
}

// Only built-in filters and extraction declare selectors. Custom hooks see mapped nodes.
function selectsChangedTag(selector: string, name: string, rule: GroupedList) {
  let start = 0
  for (let i = 0; i <= selector.length; i++) {
    if (selector[i] === '[') {
      const end = findAttributeEnd(selector, i)
      i = end < 0 ? selector.length - 1 : end
    }
    else if (i === selector.length || selector[i] === ',') {
      const part = selector.slice(start, i).trim()
      const tag = part.split(/[.#[\]]/, 1)[0]!
      if (tag === name || Object.hasOwn(rule.tagOverrides, tag)
        || tag === rule.as || tag === 'li' || tag === 'ul'
        || Object.values(rule.tagOverrides).some(target => typeof target === 'string'
          ? tag === target
          : tag === 'p' || tag === 'span' || tag === 'div')
        || style(part) === style(rule.tagOverrides[rule.groupBy] as string)) {
        return true
      }
      start = i + 1
    }
  }
  return false
}

// A streaming lexical pass runs only for grouped overrides. It checks nested
// labels with built-in filters and leaves body text for the normal converter.
export type Overrides = Record<string, TagOverride | GroupedList | string>

interface SourceOverride { enter?: string, exit?: string }

export function prepareGroups<T extends SourceOverride>(
  overrides: Record<string, T | GroupedList | string> = {},
  selectors: string[],
  ranges?: [number, number][],
  filterLabel?: FilterLabel,
) {
  const ordinary: Record<string, string | T> = Object.create(null)
  for (const [name, rule] of Object.entries(overrides)) {
    if (typeof rule === 'string' || !('groupBy' in rule))
      ordinary[name] = rule
  }
  return {
    feed: createGrouping(overrides, selectors, ranges, filterLabel),
    tagOverrides: Object.keys(ordinary).length ? ordinary : undefined,
  }
}

export function createGrouping(overrides: Record<string, SourceOverride | GroupedList | string>, selectors: string[], ranges?: [number, number][], filterLabel?: FilterLabel) {
  let rules: Map<string, GroupedList> | undefined
  for (const [name, rule] of Object.entries(overrides)) {
    if (!rule || typeof rule === 'string' || !('groupBy' in rule))
      continue
    checkGroup(rule)
    // Filters and extraction must see the original elements, including absent tags.
    if (selectors.some(selector => selectsChangedTag(selector, name, rule)))
      continue
    if (!Object.keys(rule.tagOverrides).some(child => Object.hasOwn(overrides, child)))
      (rules ??= new Map()).set(name, rule)
  }
  if (!rules)
    return

  return scanner(rules, ranges, filterLabel)
}

function scanner(rules: Map<string, GroupedList>, ranges?: [number, number][], filterLabel?: FilterLabel) {
  const { voidTags, opaque, closesP, paragraphScopes } = tags ??= createTagSets()
  let source = ''
  let cursor = 0
  let quote = 0
  let beforeValue = false
  let unquoted = false
  let scanned = 0
  let passthrough = false
  let text = ''
  let raw = ''
  let blocked = 0
  let paragraph = false
  const scopes: string[] = []
  let cell = false
  const tables: boolean[] = []
  let root = ''
  let depth = 0
  let invalid = false
  const stack: Element[] = []
  const encoder = new TextEncoder()

  function tagEnd(start: number): number {
    if (source.startsWith('<!--', start)) {
      for (let i = Math.max(start + 4, scanned); i < source.length; i++) {
        if (source[i] === '>' && (i === start + 4 || source.endsWith('--', i) || source.endsWith('--!', i)))
          return i + 1
      }
      scanned = source.length
      return -1
    }
    for (let i = Math.max(start + 1, scanned); i < source.length; i++) {
      const c = source.charCodeAt(i)
      if (quote) {
        if (c === quote)
          quote = 0
      }
      else if (c === 62) {
        return i + 1
      }
      else if (c === 32 || c === 9 || c === 10 || c === 12 || c === 13) {
        unquoted = false
      }
      else if (beforeValue) {
        beforeValue = false
        if (c === 34 || c === 39)
          quote = c
        else
          unquoted = true
      }
      else if (!unquoted && c === 61) {
        beforeValue = true
      }
    }
    scanned = source.length
    return -1
  }

  function feed(data: string, final = false) {
    if (passthrough)
      return data
    // Delay flattening a long run of partial text chunks until the next tag.
    if (!final && root && !invalid && cursor === source.length && !data.includes('<') && source.length + text.length + data.length < maxBytes) {
      text += data
      return ''
    }
    cursor += text.length
    source += text + data
    text = ''
    let output = ''
    while (cursor < source.length) {
      const start = source.indexOf('<', cursor)
      if (start === -1) {
        cursor = source.length
        break
      }
      cursor = start
      if (start + 1 === source.length)
        break
      const close = source[start + 1] === '/'
      const nameStart = start + (close ? 2 : 1)
      if (nameStart === source.length)
        break
      if (raw) {
        if (!close || source.slice(nameStart, nameStart + raw.length).toLowerCase() !== raw) {
          if (close && source.length - nameStart < raw.length)
            break
          cursor++
          continue
        }
      }
      if (!/[a-z!?]/i.test(source[nameStart]!)) {
        cursor++
        continue
      }
      const end = tagEnd(start)
      // Keep both incomplete tokens and the outer HTML context bounded.
      if (scopes.length + tables.length >= 64 || (end < 0 ? source.length : end) - start > maxBytes
        || (end - start > maxBytes / 3 && encoder.encode(source.slice(start, end)).length > maxBytes)) {
        passthrough = true
        const rest = output + source
        source = ''
        stack.length = 0
        return rest
      }
      if (end < 0)
        break
      scanned = 0
      cursor = end
      const name = source.startsWith('<!--', start) ? '!--' : source.slice(nameStart, end - 1).split(/[\t\n\f\r /]/, 1)[0]!.toLowerCase()
      const single = !close && (name === '!--' || voidTags.has(name) || (!unquoted && source[end - 2] === '/'))
      beforeValue = unquoted = false
      if (raw && name !== raw)
        continue
      if (opaque.has(name) && !single)
        raw = close ? '' : name
      // A block inside a button or template cannot close the outer paragraph.
      // Leave that subtree intact until the matching scope ends.
      if (!root && paragraph) {
        if (!single && paragraphScopes.has(name)) {
          if (!close)
            scopes.push(name)
          else if (scopes.at(-1) === name)
            scopes.pop()
          continue
        }
        if (scopes.length)
          continue
      }
      if (name === 'table' && !single) {
        if (close)
          cell = tables.pop() ?? false
        else
          tables.push(cell)
      }
      if (name === 'tr' || name === 'td' || name === 'th')
        cell = !close && !single && name !== 'tr'
      if (name === 'pre' && !single)
        blocked = Math.max(0, blocked + (close ? -1 : 1))
      if (name === 'p')
        paragraph = !close && !single
      else if (paragraph && !close && closesP.has(name))
        paragraph = false
      if (!root) {
        if (blocked || cell || close || single || (paragraph && name !== 'p') || !rules.has(name))
          continue
        output += source.slice(0, start)
        source = source.slice(start)
        cursor -= start
        root = name
        invalid = false
      }
      const offset = cursor - (end - start)
      if (name === root && !single)
        depth += close ? -1 : 1
      if (stack.length >= 64 || cursor > maxBytes)
        invalid = true
      if (!invalid) {
        let parent = stack.at(-1)
        if (parent && (parent.name === 'p' || parent.name === 'li')
          && (close ? stack.at(-2)?.name === name : parent.name === name)) {
          parent.close = parent.end = offset
          stack.pop()
          parent = stack.at(-1)
        }
        const parentRule = rules.get(stack.at(-2)?.name ?? '')
        // HTML permits omitted end tags before the next term or definition.
        if (parent && parentRule && Object.hasOwn(parentRule.tagOverrides, parent.name)
          && ((!close && Object.hasOwn(parentRule.tagOverrides, name)) || (close && name === stack.at(-2)?.name))) {
          parent.close = parent.end = offset
          stack.pop()
          parent = stack.at(-1)
        }
        if (close) {
          if (!parent || parent.name !== name) {
            invalid = true
          }
          else {
            parent.close = offset
            parent.end = cursor
            stack.pop()
            if (!depth) {
              const html = source.slice(0, cursor)
              const mapped = encoder.encode(html).length <= maxBytes ? render(html, parent, rules, filterLabel) : html
              if (ranges && mapped !== html)
                ranges.push([output.length, output.length + mapped.length])
              output += mapped
            }
          }
        }
        else {
          const element: Element = { name, start: offset, body: cursor, close: cursor, end: cursor, children: [] }
          parent?.children.push(element)
          if (!single)
            stack.push(element)
        }
      }
      if (!depth) {
        if (invalid)
          output += source.slice(0, cursor)
        source = source.slice(cursor)
        cursor = 0
        root = ''
        stack.length = 0
      }
    }
    if (final)
      return output + source
    if (root && source.length > maxBytes)
      invalid = true
    if (!root || invalid) {
      output += source.slice(0, cursor)
      source = source.slice(cursor)
      scanned = Math.max(0, scanned - cursor)
      cursor = 0
    }
    return output
  }
  return feed
}
