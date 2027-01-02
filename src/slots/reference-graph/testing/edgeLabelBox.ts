/** jsdom has no `getBBox`, which React Flow asks for the box behind the label of a line. For every test that draws a graph with a problem or a harness on a line. */
export function giveLabelsABox(): void {
  Object.defineProperty(SVGElement.prototype, 'getBBox', { configurable: true, value: () => new DOMRect(0, 0, 20, 10) })
}
