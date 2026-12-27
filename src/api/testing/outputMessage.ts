// The shell's side of an output Channel message, for tests — the inverse of `splitOutputMessage` (`../outputBatch.ts`, which names the format's home).

/** One message carrying `frames` in order. */
export function joinOutputFrames(...frames: Array<ArrayBuffer | Uint8Array>): ArrayBuffer {
  const parts = frames.map((frame) => (frame instanceof Uint8Array ? frame : new Uint8Array(frame)))
  const message = new Uint8Array(parts.reduce((length, part) => length + 4 + part.length, 0))
  const view = new DataView(message.buffer)
  let at = 0
  for (const part of parts) {
    view.setUint32(at, part.length, false)
    message.set(part, at + 4)
    at += 4 + part.length
  }
  return message.buffer
}
