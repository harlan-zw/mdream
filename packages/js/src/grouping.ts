import type { GroupedList } from './grouped-list'
import type { ParseState } from './parse'
import type { ElementNode, EngineOptions, NodeEvent, TextNode } from './types'
import { ELEMENT_NODE, NodeEventEnter, NodeEventExit, TAG_P, TAG_PRE, TAG_TD, TAG_TH, TagIdMap, TEXT_NODE } from './const'
import { checkGroup } from './grouped-list'
import { shouldProtectDecodedEntityReferences } from './parse'
import { tagHandlers } from './tags'
import { decodeHTMLEntities } from './utils'

interface Part {
  node: ElementNode | TextNode
  children: Part[]
  closed?: boolean
  label?: string
}

function style(name: string) {
  return name === 'b' ? 'strong' : name === 'i' ? 'em' : name
}

type Handler = (event: NodeEvent) => void

/** Hold parsed events only inside a candidate. The renderer sees either all original events or a complete list. */
export function groupEvents(overrides: NonNullable<EngineOptions['tagOverrides']>, state: ParseState, render: Handler, item?: (enter: boolean) => void): Handler {
  const rules = new Map<string, GroupedList>()
  for (const name in overrides) {
    const rule = overrides[name]
    if (rule && typeof rule !== 'string' && 'groupBy' in rule) {
      checkGroup(rule)
      if (!Object.keys(rule.tagOverrides).some(key => Object.hasOwn(overrides, key)))
        rules.set(name, rule)
    }
  }
  if (!rules.size)
    return render
  state.finalizing = false
  if (!state.tagOverrideHandlers?.size)
    state.tagOverrideHandlers = undefined
  const depth = state.depthMap
  const stack: Part[] = []
  const encoded = new WeakSet<TextNode>()
  let size = 0
  const encoder = new TextEncoder()

  function inline(part: Part): boolean {
    const node = part.node
    return !('name' in node) || node.excludedFromMarkdown || node.tagHandler?.excludesTextNodes
      || (!rules.has(node.name) && (node.tagHandler?.isInline ?? node.tagId === undefined) && part.children.every(inline))
  }

  function visible(part: Part): string {
    const node = part.node
    if (node.excludedFromMarkdown || node.tagHandler?.excludesTextNodes)
      return ''
    if ('value' in node)
      return encoded.has(node) ? decodeHTMLEntities(node.value) : node.value
    return part.children.map(visible).join('')
  }

  function wrap(name: string, children: Part[]): Part {
    const id = TagIdMap[name as keyof typeof TagIdMap]
    return { node: { type: ELEMENT_NODE, name, attributes: {}, depth: 0, index: 0, tagId: id, tagHandler: tagHandlers[id], depthMap: depth }, children, closed: true }
  }

  function list(part: Part, rule: GroupedList): Part | undefined {
    const { groupBy, tagOverrides: targets } = rule
    const rows: Part[] = []
    let label: Part | undefined
    let bodies: Part[] = []
    function finish() {
      if (!label || !bodies.length || !label.children.every(inline))
        return false
      const title = targets[groupBy] as string
      const heading = wrap(title, label.children)
      heading.label = style(title)
      const parts = [heading]
      let run: Part[] | undefined
      function append(name: string, child: Part) {
        if (!run)
          parts.push(wrap(name, run = []))
        run.push(child)
      }
      for (const body of bodies) {
        const target = targets[(body.node as ElementNode).name]!
        if (typeof target !== 'string' && bodies.length === 1) {
          if (body.children.every(inline)) {
            const sep = target.joinSingle
            const suffix = sep.trimEnd()
            const value = visible(label).trimEnd().endsWith(suffix) ? sep.slice(suffix.length) : sep
            if (value)
              parts.push({ node: { type: TEXT_NODE, value, depth: 0, index: 0, containsWhitespace: true }, children: [] })
            for (const child of body.children)
              parts.push(child)
          }
          else {
            for (const child of body.children) {
              if (inline(child)) {
                if (run || !('value' in child.node) || child.node.value.trim())
                  append('p', child)
              }
              else {
                run = undefined
                parts.push(child)
              }
            }
          }
        }
        else if (typeof target !== 'string' || target === 'li') {
          append('ul', wrap('li', body.children))
        }
        else {
          run = undefined
          parts.push(wrap(target, body.children))
        }
      }
      rows.push(wrap('li', parts))
      return true
    }
    for (const child of part.children) {
      const node = child.node
      if ('value' in node) {
        if (node.value.trim())
          return
      }
      else if (node.excludedFromMarkdown || node.tagHandler?.excludesTextNodes || node.tagHandler?.isNonNesting) {
        return
      }
      else if (node.name === groupBy) {
        if (label && !finish())
          return
        label = child
        bodies = []
      }
      else if (label && Object.hasOwn(targets, node.name)) {
        bodies.push(child)
      }
      else {
        return
      }
    }
    return finish() ? wrap(rule.as, rows) : undefined
  }

  function emit(part: Part, parent: ElementNode | null | undefined, index: number, group: boolean, emphasis = '', root = false) {
    const source = part.node
    let mapped: Part | undefined
    if (group && 'name' in source && source.depth && !source.excludedFromMarkdown) {
      const rule = rules.get(source.name)
      if (rule)
        mapped = list(part, rule)
      if (rule && !mapped)
        group = false
      if (emphasis && style(source.name) === emphasis)
        mapped = wrap('span', part.children)
    }
    const { node, children, closed } = mapped ?? part
    if (part.label) {
      const last = children.at(-1)?.node
      if (last && 'value' in last)
        last.value = last.value.trimEnd()
    }
    // Children of a source element keep the parser's index: it numbers list items only.
    const fromSource = !mapped && node.depth > 0
    node.parent = parent
    node.depth = (parent?.depth ?? 0) + 1
    node.index = index
    if ('name' in node && node.tagId !== undefined)
      depth[node.tagId]!++
    if ('value' in node && encoded.has(node))
      node.value = decodeHTMLEntities(node.value, false, shouldProtectDecodedEntityReferences(state))
    render({ type: NodeEventEnter, node })
    if ('name' in node) {
      const generated = root && mapped
      const label = part.label ?? emphasis
      for (let i = 0; i < children.length; i++) {
        if (generated)
          item?.(true)
        emit(children[i]!, node, fromSource ? children[i]!.node.index : i, group && node.tagId !== TAG_PRE && node.tagId !== TAG_TD && node.tagId !== TAG_TH, label)
        if (generated)
          item?.(false)
      }
      if (closed) {
        if (node.tagId !== undefined)
          depth[node.tagId]!--
        render({ type: NodeEventExit, node })
      }
    }
  }

  return (event) => {
    const node = event.node as ElementNode | TextNode
    if (!stack.length) {
      if (event.type !== NodeEventEnter || node.type !== ELEMENT_NODE || !rules.has((node as ElementNode).name) || node.excludedFromMarkdown
        || depth[TAG_PRE] || depth[TAG_TD] || depth[TAG_TH] || (depth[TAG_P] && (node as ElementNode).tagId !== TAG_P)) {
        return render(event)
      }
      size = 0
      state.deferredEntities = encoded
    }
    const root = stack[0]
    if (event.type === NodeEventEnter) {
      // Streams can discard this text in the parser before it reaches us.
      if (node.type === TEXT_NODE && node.excludedFromMarkdown)
        return
      const part: Part = { node, children: [] }
      stack.at(-1)?.children.push(part)
      if ('name' in node) {
        stack.push(part)
        size += 64 + node.name.length
        for (const key in node.attributes)
          size += encoder.encode(key).length + encoder.encode(node.attributes[key]).length
      }
      else {
        size += encoder.encode(node.value).length
      }
    }
    else {
      stack.pop()!.closed = true
    }
    if (stack.length && stack.length < 64 && size <= 1024 * 1024)
      return
    const first = root ?? stack[0]!
    for (const part of stack) {
      const id = (part.node as ElementNode).tagId
      if (id !== undefined)
        depth[id]!--
    }
    state.deferredEntities = undefined
    emit(first, first.node.parent, first.node.index, !stack.length && !state.finalizing, '', true)
    stack.length = 0
  }
}
