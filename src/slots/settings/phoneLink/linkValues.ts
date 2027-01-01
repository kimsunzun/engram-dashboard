// What the shell of a phone can read of a typed server or address, checked before it is sent: it refuses one in English, with no reason a page could go by,
//   and a wrong value has to be said at its field (ADR-0607 decision 6).
// ★Promise: mirrors `read_methods` (by `check_relay_url`) and `read_pc` in src-tauri/src/mobile/link/mod.rs★ — change both sides together. The shell still
//   checks.

/** A server's address as `check_relay_url` reads it: both parsers follow the WHATWG URL standard. */
export function isServerUrl(text: string): boolean {
  return URL.canParse(text)
}

const V4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3}):(\d+)$/
const V6 = /^\[([0-9a-fA-F:.]+)(?:%\d+)?\]:(\d+)$/

/** `ip:port` or `[ip]:port`, as Rust's `SocketAddr` reads it: no host name, and no octet with a leading zero. */
export function isSocketAddress(text: string): boolean {
  const v4 = V4.exec(text)
  if (v4 !== null) return Number(v4[5]) <= 65_535 && v4.slice(1, 5).every(octet => Number(octet) <= 255 && String(Number(octet)) === octet)
  const v6 = V6.exec(text)
  return v6 !== null && Number(v6[2]) <= 65_535 && URL.canParse(`http://[${v6[1]}]/`)
}
