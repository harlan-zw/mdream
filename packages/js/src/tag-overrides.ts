import type { GroupedList } from './grouped-list'
import type { TagHandler, TagOverride } from './types'
import { TagIdMap } from './const'

export function buildTagOverrideHandlers(
  overrides: Record<string, TagOverride | GroupedList | string>,
  tagHandlers: Record<number, TagHandler>,
): Map<string, TagHandler> {
  const result = new Map<string, TagHandler>()

  for (const tagName in overrides) {
    const override = overrides[tagName]
    if (!override || (typeof override === 'object' && 'groupBy' in override))
      continue

    if (typeof override === 'string') {
      const targetId = TagIdMap[override as keyof typeof TagIdMap]
      if (targetId !== undefined)
        result.set(tagName, { ...tagHandlers[targetId], aliasTagId: targetId })
      continue
    }

    const baseId = TagIdMap[tagName as keyof typeof TagIdMap]
    const baseHandler = baseId === undefined ? undefined : tagHandlers[baseId]
    // A custom element stays inline, as without an override and in the Rust engine.
    const handler: TagHandler = baseHandler ? { ...baseHandler } : baseId === undefined ? { isInline: true } : {}

    if (override.enter !== undefined) {
      const output = override.enter
      handler.enter = () => output
      handler.literalEnter = true
      let hashes = 0
      while (hashes < 7 && output.charCodeAt(hashes) === 35)
        hashes++
      handler.literalEnterHeading = hashes > 0 && hashes <= 6
        && (output.charCodeAt(hashes) === 32 || output.charCodeAt(hashes) === 9)
    }
    if (override.exit !== undefined) {
      const output = override.exit
      handler.exit = () => output
      handler.literalExit = true
      handler.literalExitHasOutput = output.length > 0
    }
    if (override.spacing !== undefined)
      handler.spacing = override.spacing
    if (override.isInline !== undefined)
      handler.isInline = override.isInline
    if (override.isSelfClosing !== undefined)
      handler.isSelfClosing = override.isSelfClosing
    if (override.collapsesInnerWhiteSpace !== undefined)
      handler.collapsesInnerWhiteSpace = override.collapsesInnerWhiteSpace

    result.set(tagName, handler)
  }

  return result
}
