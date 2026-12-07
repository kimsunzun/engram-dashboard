# TLS fixtures for `tests/runtime_fetch.rs`

A throwaway certificate authority and one server certificate for `127.0.0.1` and `localhost`, so the runtime downloader's
HTTPS path can be tested against a local server (ADR-0469).

- `test-ca.der` — the CA certificate (ECDSA P-256, valid 2026-12-07 to 2126). Only these tests trust it, through
  `HttpFetcher::for_tests` under the agent crate's `test-support` feature.
- `test-server.der` — the server certificate the CA signed (SAN `IP:127.0.0.1`, `DNS:localhost`, server auth only).
- `test-only-server-key.pk8.der` — **the server certificate's private key, for these tests only.** It is public on
  purpose, guards nothing, and must never be trusted or reused anywhere else.

The CA's own private key was not kept. To replace the set, generate a new CA and server certificate with the same
extensions (CA: `basicConstraints = critical, CA:TRUE`, `keyUsage = critical, keyCertSign, cRLSign`; server:
`basicConstraints = critical, CA:FALSE`, `keyUsage = critical, digitalSignature`, `extendedKeyUsage = serverAuth`,
`subjectAltName = IP:127.0.0.1, DNS:localhost`) and write the certificates as DER and the key as unencrypted PKCS#8 DER.
