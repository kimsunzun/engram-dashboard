// Test helper: the two selection rules of a row stylesheet read as raw text (`?raw`) — the rule that applies the selected look of
//   `rowStates.css` (active) and the one that applies its unfocused look (inactive) — and a class-level specificity, so a test
//   can check that the active rule wins where both match.

export interface SelectionFills {
  active: string
  inactive: string
}

/** The selector of each rule; throws unless each look is applied by exactly one selector. */
export function selectionFills(css: string): SelectionFills {
  const rules = [...css.replace(/\/\*[\s\S]*?\*\/|@reference[^;]*;/g, '').matchAll(/([^{}]+)\{([^}]*)\}/g)]
  const one = (look: string) => {
    const selectors = rules.filter(m => m[2].includes(`@apply ${look};`)).flatMap(m => m[1].split(',').map(s => s.trim()))
    if (selectors.length !== 1) throw new Error(`expected one selector applying ${look}, found ${selectors.length}`)
    return selectors[0]
  }
  return { active: one('row-selected-look'), inactive: one('row-selected-inactive-look') }
}

/**
 * The class-level specificity of `selector`: its attribute selectors, classes and pseudo-classes, `:has()` and `:not()` counted by
 * their argument. Ids, type selectors and `:where()` are not handled — the row stylesheets use none.
 */
export function classSpecificity(selector: string): number {
  return (selector.match(/\[|\.[A-Za-z_-]|:(?!has\(|not\()[A-Za-z-]+/g) ?? []).length
}
