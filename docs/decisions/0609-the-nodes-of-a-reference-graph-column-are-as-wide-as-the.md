# ADR-0609: The nodes of a reference graph column are as wide as the widest text in it

- Status: Accepted (2027-01-01, basis: user decision of 2027-01-01 for one width per column, quoted below; the limits 96 and 240 are main (Claude) decisions, shown to the user; not yet built when this was written)
- Related: ADR-0427 (coordinates are a screen fact) · `docs/conventions/ui-rules.md` R46 · `docs/research/graph-node-size-2027-01-01.md` · `docs/process/S104-graph-node-width/node-width.html`

## Context
Every node was 190 x 46 px whatever its text, so short names filled less than half of the box. User: 「각 노드가 너무 공간이 남는거 아님?」, 「노드가 쓸데없이 너무 커서 공간을 많이 차지하는것 같음.」 No record gives a reason for 190.

## Decision
1. **All nodes of one column have the same width: that of the widest text in the column** (user 「이런식의 형태로 일관되어있으면 열맞춤이 맞는데 애매하긴하네 일단 이걸로 하자.」). Both lines count: the kind with what stands at its right, and the name.
2. **Never under 96 px or over 240 px.** A name that does not fit is cut with an ellipsis, as before.
3. **In the block of unused items each column of the block follows the same rule.**
4. Height (46) and the gaps between nodes stay.

## Rejected alternatives
- **Each node as wide as its own text** — 「왜냐하면 이름마다 맞춤은 약간 들쑥날쑥할것같아서.」 Most graphs that only show names do it (6 of the 10 view-only graphs in the report), but it does not make the graph narrower: the next column starts after the widest node of this one either way (635 px both ways in the picture). Grounds: quantitative, and rejected directly by the user.
- **One fixed width for all (190, as before)** — the reason for this change. Products that do it put status or facts into the node. Grounds: rejected directly by the user.

## Rationale
- GitLab's pipeline graph has one width per column (240 to 384 px).
- 96 fits a short file name (`evening.yaml`) and every kind label but the longest (`INSTRUCTIONS` needs about 106, so its column is at least that wide); 240 is near GitLab's minimum and Dify's node. No product in the report limits a text-sized box on both sides, so the pair is ours.

## Consequences / invariants
- ★The width is part of the layout's result★: what places, draws, centres on or fits a node takes its width from there, never from a constant.
- The text must be measured before the layout, in the font the node is drawn with, and again when the font or the language changes.
- One long name widens its whole column, up to 240.
- The user calls the choice provisional (「일단」): one width per node stays possible without changing anything but the width rule and the left alignment.
