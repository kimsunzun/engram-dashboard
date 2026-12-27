# Why the first start of a claude agent took over 12 s on the second PC (T-300)

Measured 2026-12-27 on the two PCs of the S37 test (release build of c7977225). The limit itself is already 30 s on `v0.5.0/fix/tracking-sweep` (S78, `f76a0f5e`, not merged when this was written); its archive line says the cause was never confirmed. This is the evidence.

**Finding:** opening many small files for the first time is slow on that PC's hard disk. It supports the cold-disk cause and explains why the second try works. The failing start itself was not traced, so it stays a strong inference.

## What happened
- The agent had run for about 13 h, was stopped in the tree (14:15:13) and activated again: `initialize: no answer within 12 s` at 14:17:58. The next activation worked: node 14:18:19, `claude` 14:18:22. After the daemon kill at 14:26 the first activation worked too (files read minutes before).
- So it is not only the first start after a boot. Two mails held for the agent were not lost by the failed start.

## Numbers
The adapter loads 317 module files (5.4 MB) up to its answer to `initialize` (counted with a node loader hook).

| | Second PC (HDD ST1000DM003, 8 GB RAM, Defender real-time on) | This PC (SSD) |
|---|---|---|
| `initialize`, files in the cache | 1.0 – 1.3 s | 0.55 – 0.57 s |
| `initialize`, file contents dropped from the cache only | 3.6 s | 0.59 – 0.61 s |
| 317 small files not opened that day, first open + read | 8.9 s and 8.0 s | 0.09 s and 0.06 s |
| the same, open only | 7.8 s (reading them after that 0.05 s) | 0.03 s |
| the same files again | 0.03 – 0.04 s | 0.03 s |

- About 25 ms per first open. 8 – 9 s for the files + 1 s for a warm start + starting `node.exe` (91 MB) and folder lookups (not measured) reaches the 12 s limit.
- Opening alone already brought the contents into the cache, so something reads the file at open. Defender's real-time scan is the likely one; not checked.

## Not shown
- The failing start was not recorded (no process or disk trace).
- The 317 test files are Engram's bundled `npm` files, not the adapter's: other sizes and places on the disk.
- Whether 30 s is enough on that PC after a restart. By these numbers it is, with room to spare.

## Idea, not decided
Ship the claude adapter as one bundled file, as the codex adapter already is. That removes most of the opens, so the first start gets fast instead of only allowed to be slow (T-328).
