# S42 — Unix port (Linux first, macOS alongside)

Make the workspace build and pass its tests on Linux and macOS, measured by the manual cross-platform probe (`.github/workflows/cross-platform.yml`, ADR-0397). Order: unblock the build → read the test failure list → split it into test-fixture failures and missing unix implementations → fill them until the probe is green on both OSes. GUI checks (WSL2 for Linux, a real Mac for macOS) come after.
