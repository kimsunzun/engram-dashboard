// Test helper: the two selection-fill rules of a row stylesheet read as raw text (`?raw`) — the rule that sets
//   `--row-selected-bg` (active) and the one that sets `--row-selected-inactive-bg` (inactive) — and a class-level specificity, so a test
//   can check that the active rule wins where both match.

export interface SelectionFills {
  active: string
  inactive: string
}

/** The selector of each fill rule; throws unless each fill is set by exactly one selector. */
export function selectionFills(css: string): SelectionFills {
  const rules = [...css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{([^}]*)\}/g)]
  const one = (fill: string) => {
    const selectors = rules.filter(m => m[2].includes(fill)).flatMap(m => m[1].split(',').map(s => s.trim()))
    if (selectors.length !== 1) throw new Error(`expected one selector setting ${fill}, found ${selectors.length}`)
    return selectors[0]
  }
  return { active: one('var(--row-selected-bg)'), inactive: one('var(--row-selected-inactive-bg)') }
}

/**
 * The class-level specificity of `selector`: its attribute selectors, classes and pseudo-classes, `:has()` and `:not()` counted by
 * their argument. Ids, type selectors and `:where()` are not handled — the row stylesheets use none.
 */
export function classSpecificity(selector: string): number {
  return (selector.match(/\[|\.[A-Za-z_-]|:(?!has\(|not\()[A-Za-z-]+/g) ?? []).length
}
