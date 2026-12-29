// splitOutputMessage — one output Channel message taken apart into its frames (format = src-tauri `daemon_client/output_batch.rs`).

import fc from 'fast-check'
import { afterEach, describe, expect, it, vi } from 'vitest'

import goldenSource from '../../src-tauri/src/daemon_client/output_batch_golden.json?raw'
import { splitOutputMessage } from './outputBatch'
import { joinOutputFrames } from './testing/outputMessage'
import { decodeOutputFrame, decodeReplayMarker } from './wsFrame'

// Written by hand from the shell's format; `output_batch.rs` tests its builder against the same file.
const golden = JSON.parse(goldenSource) as { agent_id: string; frames: string[]; message: string }

const fromHex = (hex: string): Uint8Array => Uint8Array.from(hex.match(/../g) ?? [], (byte) => parseInt(byte, 16))
const lists = (frames: ArrayBuffer[]): number[][] => frames.map((frame) => Array.from(new Uint8Array(frame)))
const message = (...bytes: number[]): ArrayBuffer => Uint8Array.from(bytes).buffer

afterEach(() => {
  vi.restoreAllMocks()
})

describe('splitOutputMessage', () => {
  it('reads the golden message of the shell: two frames with the replay marker in its place', () => {
    const frames = splitOutputMessage(fromHex(golden.message).buffer as ArrayBuffer)
    expect(lists(frames)).toEqual(golden.frames.map((hex) => Array.from(fromHex(hex))))
    expect(decodeOutputFrame(frames[0])).toMatchObject({ tag: 0, agentId: golden.agent_id, epoch: 3, seq: 5 })
    expect(decodeReplayMarker(frames[1])).toMatchObject({ agentId: golden.agent_id, gen: 9n, truncated: true, replayFrom: 5, pty: { cols: 120, rows: 36, conpty: true } })
    expect(decodeReplayMarker(frames[1])?.ptySizes).toEqual([
      { from_seq: 5, cols: 80, rows: 24 },
      { from_seq: 6, cols: 120, rows: 36 },
    ])
    expect(decodeOutputFrame(frames[2])).toMatchObject({ tag: 1, agentId: golden.agent_id, epoch: 3, seq: 6 })
  })

  it('reads no frame, one frame and an empty frame', () => {
    expect(splitOutputMessage(message())).toEqual([])
    expect(lists(splitOutputMessage(message(0, 0, 0, 2, 7, 8)))).toEqual([[7, 8]])
    expect(lists(splitOutputMessage(message(0, 0, 0, 0, 0, 0, 0, 1, 9)))).toEqual([[], [9]])
  })

  it('reads a number array the same way', () => {
    expect(lists(splitOutputMessage([0, 0, 0, 2, 7, 255, 0, 0, 0, 1, 9]))).toEqual([[7, 255], [9]])
  })

  it.each([
    ['a length past the end', [0, 0, 0, 1, 7, 0, 0, 0, 3, 8, 9]],
    ['a length cut short', [0, 0, 0, 1, 7, 0, 0, 0]],
    ['a length no message can have', [0, 0, 0, 1, 7, 255, 255, 255, 255, 8]],
  ])('%s ends the walk with one log line; the frame before it is returned', (_name, bytes) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    expect(lists(splitOutputMessage(message(...bytes)))).toEqual([[7]])
    expect(warn).toHaveBeenCalledTimes(1)
  })

  it('gives back any list of frames, from a buffer and from a number array', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    fc.assert(
      fc.property(fc.array(fc.uint8Array({ maxLength: 300 }), { maxLength: 12 }), (frames) => {
        const joined = joinOutputFrames(...frames)
        const expected = frames.map((frame) => Array.from(frame))
        expect(lists(splitOutputMessage(joined))).toEqual(expected)
        expect(lists(splitOutputMessage(Array.from(new Uint8Array(joined))))).toEqual(expected)
      }),
    )
    expect(warn).not.toHaveBeenCalled()
  })
})
