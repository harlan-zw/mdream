import type { ElementNode, PluginSetup, PluginState, TransformPlugin } from '../types'
import { parseSelector } from '../libs/query-selector'
import { createPlugin } from '../pluggable/plugin'

export interface ExtractedElement extends ElementNode {
  textContent: string
}

type ExtractionCallback = (element: ExtractedElement, state: PluginState) => void

/** Extract matching elements through the composable JavaScript plugin interface. */
export function extractionPlugin(selectors: Record<string, ExtractionCallback>): PluginSetup {
  // Parse selectors and create matcher-callback pairs
  const matcherCallbacks = Object.entries(selectors).map(([selector, callback]) => ({
    selector,
    matcher: parseSelector(selector),
    callback,
  }))
  return createPlugin(() => createExtractionHooks(matcherCallbacks))
}

/** Fresh hooks for one conversion: tracked elements belong to one document. */
function createExtractionHooks(matcherCallbacks: { selector: string, matcher: ReturnType<typeof parseSelector>, callback: ExtractionCallback }[]): TransformPlugin {
  // Track elements we're currently collecting content for
  const trackedElements = new Map<ElementNode, { textContent: string, callbacks: ExtractionCallback[] }>()

  const hooks = createPlugin({
    onNodeEnter(element) {
      // Check if this element matches any of our selectors
      let callbacks: ExtractionCallback[] | undefined
      for (let i = 0; i < matcherCallbacks.length; i++) {
        const { matcher, callback } = matcherCallbacks[i]!
        if (matcher.matches(element)) {
          callbacks ||= []
          callbacks.push(callback)
        }
      }
      if (callbacks)
        trackedElements.set(element, { textContent: '', callbacks })
    },

    processTextNode(textNode) {
      // Add text content to any tracked ancestor elements
      let currentParent = textNode.parent
      while (currentParent) {
        const tracked = trackedElements.get(currentParent)
        if (tracked) {
          tracked.textContent += textNode.value
        }
        currentParent = currentParent.parent as ElementNode | null
      }
      // Return undefined to indicate no transformation
      return undefined
    },

    onNodeExit(element, state) {
      // Check if we were tracking this element
      const tracked = trackedElements.get(element)
      if (tracked) {
        for (let i = 0; i < tracked.callbacks.length; i++) {
          // Each matching handler receives its own extracted element object.
          const extractedElement: ExtractedElement = {
            ...element,
            depthMap: element.depthMap,
            attributes: { ...element.attributes },
            textContent: tracked.textContent.trim(),
          }
          tracked.callbacks[i]!(extractedElement, state)
        }

        // Stop tracking this element
        trackedElements.delete(element)
      }
    },
  })
  return Object.assign(hooks, { sourceSelectors: () => matcherCallbacks.map(({ selector }) => selector) })
}
