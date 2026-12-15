/** Map direct children to a list. A label starts each group. */
export interface GroupedList {
  as: 'ul' | 'ol'
  groupBy: string
  tagOverrides: Record<string, string | { as: 'li', joinSingle: string }>
  enter?: never
  exit?: never
}

/** Render definition lists as Markdown, keeping ambiguous groups unchanged. */
export const definitionList = {
  dl: {
    as: 'ul',
    groupBy: 'dt',
    tagOverrides: { dt: 'strong', dd: { as: 'li', joinSingle: ': ' } },
  },
} as const satisfies Record<string, GroupedList>

// Only emit known element names. The separator is text, never markup.
export function checkGroup(rule: GroupedList): void {
  const children = rule.tagOverrides
  const label = children && Object.hasOwn(children, rule.groupBy) && children[rule.groupBy]
  if ((rule.as !== 'ul' && rule.as !== 'ol') || !rule.groupBy || typeof label !== 'string'
    || !['strong', 'b', 'em', 'i', 'span', 'code'].includes(label)) {
    throw new TypeError('A grouped list needs a ul or ol and an inline groupBy label.')
  }
  for (const target of Object.values(children)) {
    if (typeof target === 'string'
      ? !['strong', 'b', 'em', 'i', 'span', 'code', 'li', 'p', 'div'].includes(target)
      : target?.as !== 'li' || typeof target.joinSingle !== 'string') {
      throw new TypeError('Invalid grouped list child override.')
    }
  }
}
