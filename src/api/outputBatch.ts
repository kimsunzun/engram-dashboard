// The messages of this window's output Channel — the shell sends the frames of a few milliseconds as one message. Format, size limit and order promise
// are stated in `src-tauri/src/daemon_client/output_batch.rs` (the only place that builds one); `splitOutputMessage` is the only place that takes one apart.
// ADR-0046

const LENGTH_PREFIX = 4

/**
 * The frames of one Channel message, in order: a sequence of `[length: u32 big endian][frame bytes]`. A length that does not fit in what is left ends
 * the walk with one log line; the frames before it are returned. `raw` is a number array when Tauri's fetch of a large body failed once and it fell back.
 */
export function splitOutputMessage(raw: ArrayBuffer | number[]): ArrayBuffer[] {
  const message = Array.isArray(raw) ? Uint8Array.from(raw).buffer : raw
  const view = new DataView(message)
  const frames: ArrayBuffer[] = []
  let at = 0
  while (at < message.byteLength) {
    const left = message.byteLength - at - LENGTH_PREFIX
    const length = left >= 0 ? view.getUint32(at, false) : null
    if (length === null || length > left) {
      console.warn(
        `[splitOutputMessage] bad length ${String(length)} at byte ${at} of ${message.byteLength} — the rest is dropped (${frames.length} frames read)`,
      )
      break
    }
    at += LENGTH_PREFIX
    frames.push(message.slice(at, at + length))
    at += length
  }
  return frames
}
