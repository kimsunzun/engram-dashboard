// node scripts/build-output/cargo.mjs <build|test|check> <arguments of cargo…>
// ADR-0543: every script that builds into `target/debug` calls this instead of cargo — cargo's JSON messages are the only place that
//   names the units it found fresh, and what no record names is removed.
// Nothing here asks "am I the main module": when that comparison fails (a junction, another drive-letter case) the build would be
//   skipped with exit 0. Code to import is in run-cargo.mjs.
import { runCargo } from './run-cargo.mjs'

process.exitCode = await runCargo(process.argv.slice(2))
