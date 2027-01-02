# Errors — todo board (actual progress from CI evidence)

_Last verified: 2027-01-02 (`6f0d3fd`, run `53264376896`). Tick an item only from a fresh GitHub
Actions run whose save commit names the pushed sha and whose logs changed.
**Open = unticked. Completed = ticked and moved out of the open list.**
Evidence key: `ci/trigger` bump → Actions run → `save-ci-records` commit →
committed `ci/logs/*`, `ci/test-history/v0.9.1/*-test.log`,
`ci/out/conformance-matrix/report.json`._

## Current verified snapshot

- Linux/macOS tests: **472 passed** (157 unit + 309 CLI + 2 conformance +
  4 diagnostics); 24 Linux suites `test result: ok`.
- Conformance matrix (CPython 3.11/3.12/3.13): **135 matched / 4 xfail /
  0 diverged — TARGET_MET**; floor capped at **95.0%** in
  `tests/conformance/baseline.json`. Remaining xfails are deliberate
  contracts: 090, 091, 093, 102.
- AX-009 IR verify: **58 modules, 0 failures**. AX-004 warnings: **0 errors**.
- Hardened gate: **OK** (worst +1.92% in latest committed `hardened.log`).
- Benchmarks: Suite-2 `arrays` fixed — **57243166 / 348513** (run
  `53107879968`; the latest run stopped at the TSan step before benchmarks).
- Windows graft tests: **both ok**, LNK1227 count **0** (runs `53107879968`,
  `53108784057`).
- Windows-local conformance: **135 matched / 4 gaps / 0 diverged** —
  `conformance_probes_match_cpython ... ok` (run `53250852981`). Windows job
  is red only on E4 below.
- TSan self-test: PASS/CLEAN in runs `53112842987`, `53250852981`, and
  `53251590190` (with the hardened probe, below), FAIL in `53108784057` —
  intermittent (open E2). Harness hardened in `27f9b32`: `usleep(100000)`
  between the probe's two racing accesses (suggested by Claude; still a
  race — no happens-before edge). One pass does not close E2; it needs
  several consecutive clean sanitizer steps.

## Open now

## Completed — moved out of the open list

- [x] **E3. Full-CI-green freeze gate** — one post-E1 run with every job green:
      run `53264376896` (pushed sha `bc6bd3f`, save commit `6f0d3fd`, logs
      changed). build-and-test (Linux, 472 tests, AX-004 warnings 0, AX-009
      `verified 58 modules, 0 failures`, benchmarks step), cross-platform
      macOS and Windows, sanitizers-arm64, cross-targets, conformance 3.11/3.12/
      3.13 and conformance-report (`TARGET_MET`, 135 matched / 4 xfail) all
      `success`; `continue-on-error` is not used anywhere in `ci.yml`.
      `ROADMAP.md` Phase 3 tick is left to the integrator (not edited here).
- [x] **E4. Windows ASan exception-unwind test fails to link (exit 1120)** —
      trace (run `53256895344`, verbose re-run): the only unresolved symbol was
      `sprintf`, which the UCRT exports only via `legacy_stdio_definitions.lib`;
      fixed with that library on Windows. Then the exe exited
      `0xC0000135` (DLL not found: `clang_rt.asan_dynamic-x86_64.dll` not on
      PATH; run `53258270708`), fixed by adding the runtime dir to PATH for
      the run. Then `detect_leaks is not supported on this platform` (run
      `53259361906`): evidence-based LeakSanitizer skip on Windows, the same
      caveat as macOS; ASan error, stdout and exit-status checks still run.
      Target test `ok` on Windows in `53260281999`; Windows exceptions suite
      6/6 in run `53264376896`. The same fixes applied to `tests/ffi.rs` and
      the other clang-linking tests.
- [x] **E2. TSan instrumentation self-test intermittently fails on the runner**
      — `SELFTEST: PASS - planted tsan finding caught (exit 66)` and
      `STATUS: CLEAN` (tsan `11/11 targets clean, 0 findings`) in six
      consecutive saved runs on this branch, the last being
      `53264376896` (save `6f0d3fd`), with all downstream steps completing.
      No TSan gate was weakened; the harness is unchanged from `27f9b32`.

- [x] **AX-009 committed-IR `range(...)` attributes** — downgraded in
      `8d88a9e`; run `53088388322` **58 modules, 0 failures**; still 0 in the
      latest verify log.
- [x] **macOS E0100 shared-stdlib-cache race** — atomic temp+rename in
      `src/resolve.rs` (`8d88a9e`); macOS green in `53088388322` and later runs.
- [x] **Windows graft tests died at link (LNK1227)** — errors builder
      single-definition exception slots (`bd56cfc..b386fcb`, cherry-picked as
      `56e7276` lineage); integrator runs show both graft tests `ok`, LNK1227
      count 0.
- [x] **Suite-2 `arrays` printed `0`** — loop-fill Copy-ref fix in
      `analysis.rs`; prints **57243166 / 348513**, benchmark step completes.
- [x] **Probe 066 `list.index`/`list.count` E0901** — scan-slot matching fix in
      `list_methods.rs`; probe matches CPython.
- [x] **Probe 060 print/source-order arg evaluation** — two-phase slot-deferred
      evaluation in `io.rs` (plus probe-129 render fix); probe matches CPython.
- [x] **AX-004 clippy `question_mark` in `toolchain.rs`** — integrator fix
      `7d80f44` on first combined run `53107879968`; warnings log clean on
      re-run `53108784057`.

- [x] **E1 Windows probe-121 subnormal repr (`2.0 ** -1075`)** — integrator
      verification run `53250852981`: Windows `conformance_probes_match_cpython
      ... ok` (135/4/0), Linux matrix stays 135/139 TARGET_MET. Fix (surgical
      port of the errors builder's final state, old-base hunks excluded):
      exact `2**n` codegen fold (`expr_binary.rs`, underflow edge folds only
      on Windows so Linux/macOS keep platform CRT `pow`), subnormal
      exact-expansion printing (`runtime_py_conv.rs`), `@pow` `nounwind
      nobuiltin` (no clang -O2 APFloat folding of the edge).
## Watch / not errors (do not chase)

- **AX-097 hardened variance:** `composite +5.53%` FAIL in run
  `53250852981` vs `OK` (+1.38% worst) in `53112842987` on near-identical
  code — runner variance while functional equality holds. Do not chase
  single-run hardened FAILs.
- **Doc-drift gates restored** by `partial.md` B7 (run `53112842987`, all
  gate steps green); they were absent by design while `docs/` was deleted.
- **Stale-log trap:** committed logs describe the previous run until
  `save-ci-records` lands. Always check the save-commit sha + md5 changes +
  that the job step actually ran before trusting a log.
