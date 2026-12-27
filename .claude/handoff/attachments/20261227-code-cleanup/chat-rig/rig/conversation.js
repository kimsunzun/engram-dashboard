// Synthetic conversation. Deterministic: turn i always gives the same events, so "before" and "after" see the same data.
const Q = String.fromCharCode(96)
const FENCE = Q + Q + Q
const NOUNS = ['subscription', 'replay buffer', 'scroll anchor', 'session registry', 'frame decoder', 'layout pass', 'epoch guard', 'output ring', 'input queue', 'tool bundle']
const VERBS = ['drops', 'keeps', 'reorders', 'coalesces', 'invalidates', 'flushes', 'delays', 'reuses']
const pick = (a, i) => a[i % a.length]

const CODE = {
  ts: (i) => [
    'interface Entry' + i + ' {',
    '  id: string',
    '  seq: number',
    '}',
    '',
    'export function merge' + i + '(prev: Entry' + i + '[], next: Entry' + i + '): Entry' + i + '[] {',
    '  const last = prev[prev.length - 1]',
    '  if (last && last.seq >= next.seq) {',
    '    // already delivered',
    '    return prev',
    '  }',
    '  const limit = ' + (100 + i),
    '  const out = [...prev, next]',
    '  return out.length > limit ? out.slice(-limit) : out',
    '}',
  ],
  cpp: (i) => [
    '#include <vector>',
    '#include <cstdint>',
    '',
    'struct Frame' + i + ' {',
    '    std::uint64_t seq = 0;',
    '    std::vector<std::uint8_t> bytes;',
    '};',
    '',
    'bool push(std::vector<Frame' + i + '>& ring, Frame' + i + ' frame) {',
    '    if (!ring.empty() && ring.back().seq >= frame.seq)',
    '        return false; // duplicate',
    '    if (ring.size() == ' + (256 + i) + ') ring.erase(ring.begin());',
    '    ring.push_back(std::move(frame));',
    '    return true;',
    '}',
  ],
  rust: (i) => [
    'use std::collections::VecDeque;',
    '',
    'pub struct Ring' + i + ' {',
    '    items: VecDeque<(u64, Vec<u8>)>,',
    '    cap: usize,',
    '}',
    '',
    'impl Ring' + i + ' {',
    '    pub fn push(&mut self, seq: u64, bytes: Vec<u8>) -> Option<u64> {',
    '        if self.items.len() == self.cap { self.items.pop_front(); }',
    '        self.items.push_back((seq, bytes));',
    '        // oldest sequence still held',
    '        self.items.front().map(|(s, _)| *s + ' + i + ')',
    '    }',
    '}',
  ],
}
const LANGS = ['ts', 'cpp', 'rust']

export function answerMarkdown(i) {
  const n = pick(NOUNS, i), m = pick(NOUNS, i + 3), v = pick(VERBS, i), w = pick(VERBS, i + 5)
  const lang = LANGS[i % 3]
  const out = []
  out.push('The **' + n + '** ' + v + ' the pending work of turn ' + i + ' before the ' + m + ' sees it, so the order in ' + Q + 'handler' + i + '()' + Q + ' matters. The value comes from ' + Q + 'state.current' + Q + ' and is read once per frame; reading it twice gives a different answer when a late event arrives in between, and that is the failure you saw after the reload.')
  out.push('## What changes')
  out.push([
    '- ' + Q + 'open' + i + Q + ' now ' + w + ' the ' + n + ' only when the *sequence number* moved forward',
    '- the ' + m + ' is released in the cleanup, not in the callback',
    '- a failed write reports ' + Q + 'Err(' + i + ')' + Q + ' instead of being ignored',
    '- nothing else in the module depends on the old order',
  ].join('\n'))
  if (i % 3 === 0) out.push([
    '| Case | Before | After |', '| --- | --- | ---: |',
    '| first load | ' + (40 + i) + ' ms | ' + (12 + (i % 9)) + ' ms |',
    '| reconnect | ' + (90 + i) + ' ms | ' + (31 + (i % 7)) + ' ms |',
    '| idle | ' + Q + '0' + Q + ' | ' + Q + '0' + Q + ' |',
  ].join('\n'))
  if (i % 10 === 0) out.push('The bound is $n_{' + i + '} \\le \\frac{k(k+1)}{2}$, and over a full window:\n\n$$\n\\sum_{j=1}^{k} \\frac{j^2}{' + (i + 2) + '} = \\frac{k(k+1)(2k+1)}{' + 6 * (i + 2) + '}\n$$')
  out.push(FENCE + lang + '\n' + CODE[lang](i).join('\n') + '\n' + FENCE)
  out.push('With this in place the ' + m + ' ' + v + ' at most one entry per frame. I checked the case where the window is hidden and the case where the ' + n + ' is empty; both end in the same state. The remaining risk is a caller that holds the old reference, which ' + Q + 'grep' + Q + ' shows only in the test helper. If you want it stricter, the check can move into the constructor, but then every test that builds the object by hand has to change too.')
  return out.join('\n\n')
}

const TOOLS = [
  ['Read', 'Read', (i) => ({ file_path: 'src/module' + i + '/index.ts' }), (i) => Array.from({ length: 12 }, (_, k) => k + 1 + '  export const v' + k + ' = ' + (i + k)).join('\n')],
  ['Grep', 'Search', (i) => ({ pattern: 'handler' + i, path: 'src' }), (i) => 'src/a' + i + '.ts:12: handler' + i + '()\nsrc/b' + i + '.ts:40: handler' + i + '()'],
  ['Bash', 'Command', (i) => ({ command: 'npx vitest run src/module' + i }), (i) => 'Test Files  1 passed (1)\nTests  ' + (5 + (i % 20)) + ' passed'],
]

/** One turn as StructuredEvents: user, 2 or 3 tool calls with output and result, the answer in 200-character deltas, usage, end. */
export function turnEvents(i) {
  const ev = []
  ev.push({ type: 'Structured', kind: 'user', json: JSON.stringify({ type: 'text', text: 'Turn ' + i + ': please check how the ' + pick(NOUNS, i) + ' behaves when the window is reloaded, and fix it if it loses events.', uuid: 'user-' + i }) })
  const calls = 2 + (i % 2)
  for (let k = 0; k < calls; k++) {
    const [name, category, args, out] = TOOLS[k]
    const id = 'tool-' + i + '-' + k
    ev.push({ type: 'ToolCall', name, args_json: JSON.stringify(args(i)), id, turn_id: 't' + i, message_id: null, category })
    ev.push({ type: 'ToolOutput', id, text: out(i) })
    ev.push({ type: 'ToolResult', id, outcome: 'Completed' })
  }
  const md = answerMarkdown(i)
  for (let p = 0; p < md.length; p += 200) ev.push({ type: 'TextDelta', text: md.slice(p, p + 200), turn_id: 't' + i, message_id: null })
  ev.push({ type: 'Usage', input_tokens: 1000 + i, output_tokens: 400, turn_id: 't' + i })
  ev.push({ type: 'TurnEnd', turn_id: 't' + i, outcome: { kind: 'Completed' } })
  return { ev, mdChars: md.length, items: 1 + calls + 1 + 1 + 1 } // user, tools, text, usage, separator
}

export function conversation(turns) {
  if (turns === 0) {
    const text = 'Yes, that is right.'
    return {
      ev: [
        { type: 'Structured', kind: 'user', json: JSON.stringify({ type: 'text', text: 'Is that right?', uuid: 'user-0' }) },
        { type: 'TextDelta', text, turn_id: 't0', message_id: null },
        { type: 'TurnEnd', turn_id: 't0', outcome: { kind: 'Completed' } },
      ], mdChars: text.length, items: 3,
    }
  }
  const all = { ev: [], mdChars: 0, items: 0 }
  for (let i = 1; i <= turns; i++) { const t = turnEvents(i); all.ev.push(...t.ev); all.mdChars += t.mdChars; all.items += t.items }
  return all
}

/** One more answer cut into n deltas of 20 characters. */
export function streamDeltas(n) {
  const text = answerMarkdown(9001) + '\n\n' + answerMarkdown(9002)
  return Array.from({ length: n }, (_, k) => ({ type: 'TextDelta', text: text.slice(k * 20, k * 20 + 20), turn_id: 'ts', message_id: null }))
}
