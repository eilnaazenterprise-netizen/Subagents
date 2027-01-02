//! AUDIT-ONLY boundary tests (added by the Test/Audit AI; not part of the canonical
//! 472-test suite): (1) minimal `std.datetime` vs CPython semantics, (2) AX-015 dual-ABI
//! compat<->native calls beyond the canonical int/str acceptance case, (3) native i64
//! boundary traps, (4) the four deliberate-contract xfails (090/091/093/102) re-pinned.
//! Red tests here are EVIDENCE for the audit report's classification table; the report
//! distinguishes documented contracts/deferrals from undocumented breakage.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn archx() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_archx"))
}

fn has_clang() -> bool {
    if let Ok(cc) = std::env::var("ARCHX_CC") {
        if Path::new(&cc).is_file() { return true; }
    }
    if Command::new("clang").arg("--version").output().map(|o| o.status.success()).unwrap_or(false) {
        return true;
    }
    if cfg!(windows) && Path::new(r"C:\Program Files\LLVM\bin\clang.exe").is_file() { return true; }
    false
}

fn python_cmd() -> Option<String> {
    for name in ["python3", "python"] {
        if Command::new(name).arg("--version").output().map(|o| o.status.success()).unwrap_or(false) {
            return Some(name.to_string());
        }
    }
    None
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("archx-auditb-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn exe_path(dir: &Path, stem: &str) -> PathBuf {
    let mut p = dir.join(stem);
    if cfg!(windows) { p.set_extension("exe"); }
    p
}

fn norm(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}...[clipped]", s.chars().take(max).collect::<String>()) }
}

enum Outcome {
    CompileError(String),
    Ran { stdout: String, stderr: String, code: Option<i32> },
}

fn run_archx_file(tag: &str, dir: &Path, main_file: &str) -> Outcome {
    let exe = exe_path(dir, tag);
    let build = Command::new(archx())
        .arg(dir.join(main_file))
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    if !build.status.success() || !exe.exists() {
        return Outcome::CompileError(clip(
            &format!("build-exit={:?} stderr={} stdout={}", build.status.code(), norm(&build.stderr), norm(&build.stdout)),
            1400,
        ));
    }
    let out = Command::new(&exe).current_dir(dir).output().unwrap();
    Outcome::Ran { stdout: norm(&out.stdout), stderr: norm(&out.stderr), code: out.status.code() }
}

fn run_single(tag: &str, source: &str) -> Outcome {
    let dir = temp_dir(tag);
    let src = dir.join(format!("{tag}.archx.lang"));
    fs::write(&src, source).unwrap();
    let r = run_archx_file(tag, &dir, &format!("{tag}.archx.lang"));
    let _ = fs::remove_dir_all(&dir);
    r
}

fn run_project(tag: &str, files: &[(&str, &str)], main_file: &str) -> Outcome {
    let dir = temp_dir(tag);
    for (name, body) in files {
        fs::write(dir.join(name), body).unwrap();
    }
    let r = run_archx_file(tag, &dir, main_file);
    let _ = fs::remove_dir_all(&dir);
    r
}

fn run_python(tag: &str, source: &str) -> (String, String, Option<i32>) {
    let python = python_cmd().expect("audit: python not available");
    let dir = temp_dir(&format!("{tag}-py"));
    let py = dir.join(format!("{tag}.py"));
    fs::write(&py, source).unwrap();
    let out = Command::new(&python).arg(&py).env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1").output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    (norm(&out.stdout), norm(&out.stderr), out.status.code())
}

fn check(mismatches: &mut Vec<String>, tag: &str, source: &str) {
    if python_cmd().is_none() { eprintln!("audit: skipping {tag}: no python"); return; }
    let (py_out, py_err, py_code) = run_python(tag, source);
    if py_code != Some(0) {
        mismatches.push(format!("[{tag}] AUDIT-CASE-INVALID cpython-exit={py_code:?} py-stdout={} py-stderr-tail={}",
            clip(&py_out, 500), clip(&py_err, 800)));
        return;
    }
    match run_single(tag, source) {
        Outcome::CompileError(err) => {
            mismatches.push(format!("[{tag}] COMPILE-ERROR (cpython-stdout={})\n  archx: {err}", clip(&py_out, 800)));
        }
        Outcome::Ran { stdout, stderr, code } => {
            if code != py_code || stdout != py_out {
                mismatches.push(format!("[{tag}] OUTPUT-DIFF exit archx={code:?} cpython={py_code:?}\n  archx-stdout={}\n  archx-stderr={}\n  cpython-stdout={}",
                    clip(&stdout, 1200), clip(&stderr, 600), clip(&py_out, 1200)));
            }
        }
    }
}

fn finish(area: &str, mismatches: Vec<String>) {
    assert!(mismatches.is_empty(), "AUDIT {area}: {} case(s) diverged:\n{}", mismatches.len(), mismatches.join("\n---\n"));
}

fn describe(o: &Outcome) -> String {
    match o {
        Outcome::CompileError(e) => format!("COMPILE-ERROR {e}"),
        Outcome::Ran { stdout, stderr, code } => format!("exit={code:?} stdout={} stderr={}", clip(stdout, 800), clip(stderr, 800)),
    }
}

// ---------------------------------------------------------------- std.datetime (minimal: date fields only)

#[test]
fn audit_datetime_minimal_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    let hdr = "# archx: dialect=compat, version=1\n";
    check(&mut m, "dt-invalid-feb31", &format!(r#"{hdr}import datetime
def main():
    try:
        d = datetime.date(2020, 2, 31)
        print("accepted", d.year, d.month, d.day)
    except ValueError:
        print("ValueError")
main()
"#));
    check(&mut m, "dt-invalid-leap", &format!(r#"{hdr}import datetime
def main():
    try:
        d = datetime.date(2019, 2, 29)
        print("accepted", d.year, d.month, d.day)
    except ValueError:
        print("ValueError")
    print(datetime.date(2020, 2, 29).day)
main()
"#));
    check(&mut m, "dt-year-range", &format!(r#"{hdr}import datetime
def main():
    try:
        print(datetime.date(0, 1, 1).year)
    except ValueError:
        print("ValueError-year0")
    try:
        print(datetime.date(10000, 1, 1).year)
    except ValueError:
        print("ValueError-year10000")
main()
"#));
    check(&mut m, "dt-isoformat-str", &format!(r#"{hdr}import datetime
def main():
    d = datetime.date(2020, 1, 5)
    print(d.isoformat())
    print(str(d))
main()
"#));
    check(&mut m, "dt-weekday-ordinal", &format!(r#"{hdr}import datetime
def main():
    d = datetime.date(2020, 1, 1)
    print(d.weekday())
    print(d.toordinal())
main()
"#));
    check(&mut m, "dt-compare-equal", &format!(r#"{hdr}import datetime
def main():
    a = datetime.date(2020, 1, 1)
    b = datetime.date(2020, 1, 1)
    print(a == b)
    print(a < datetime.date(2020, 1, 2))
    print(a == datetime.date(2020, 1, 2))
main()
"#));
    check(&mut m, "dt-fromisoformat-timedelta", &format!(r#"{hdr}import datetime
def main():
    d = datetime.date.fromisoformat("2020-01-31")
    print(d)
    print(d + datetime.timedelta(days=1))
main()
"#));
    check(&mut m, "dt-month-range-assert-type", &format!(r#"{hdr}import datetime
def main():
    try:
        print(datetime.date(2020, 13, 1))
    except ValueError:
        print("ValueError")
    except AssertionError:
        print("AssertionError")
main()
"#));
    finish("datetime-minimal", m);
}

// ---------------------------------------------------------------- AX-015 dual-ABI

fn expect_project(tag: &str, files: &[(&str, &str)], main_file: &str, expected: &str) -> Result<(), String> {
    match run_project(tag, files, main_file) {
        Outcome::Ran { stdout, code, .. } if code == Some(0) && stdout == expected => Ok(()),
        other => Err(format!("[{tag}] expected exit=0 stdout={expected:?}\n  got {}", describe(&other))),
    }
}

#[test]
fn audit_dual_abi_ax015_vs_contract() {
    if !has_clang() { return; }
    let mut m = Vec::new();

    // compat caller, native list return (len/index/iterate must survive the bridge)
    if let Err(e) = expect_project(
        "dual-list",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn make() -> list[int]:\n    return [1, 2, 3]\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import make\nprint(len(make()))\nprint(make()[1])\ntotal = 0\nfor v in make():\n    total = total + v\nprint(total)\n"),
        ],
        "main.ax.lang",
        "3\n2\n6\n",
    ) { m.push(e); }

    // compat caller, native bool/float returns; pinned to CPython repr (True)
    if let Err(e) = expect_project(
        "dual-bool-float",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn flag() -> bool:\n    return true\npub fn half(x: float) -> float:\n    return x * 0.5\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import flag, half\nprint(flag())\nprint(half(5.0))\n"),
        ],
        "main.ax.lang",
        "True\n2.5\n",
    ) { m.push(e); }

    // compat caller passes a heap bigint where native expects i64: silent truncation
    // would be BROKEN; a clean trap is a documented narrowing boundary (still recorded).
    if let Err(e) = expect_project(
        "dual-bigint-to-native-int",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn inc(x: int) -> int:\n    return x + 1\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import inc\nprint(inc(2 ** 100))\n"),
        ],
        "main.ax.lang",
        "1267650600228229401496703205377\n",
    ) { m.push(e); }

    // compat bool is an int subtype in CPython: True + 1 == 2 across the bridge
    if let Err(e) = expect_project(
        "dual-bool-to-native-int",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn inc(x: int) -> int:\n    return x + 1\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import inc\nprint(inc(True))\n"),
        ],
        "main.ax.lang",
        "2\n",
    ) { m.push(e); }

    // type confusion across the bridge must be a catchable TypeError, never silent garbage
    if let Err(e) = expect_project(
        "dual-str-to-native-int",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn inc(x: int) -> int:\n    return x + 1\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import inc\ntry:\n    print(inc(\"hello\"))\nexcept TypeError:\n    print(\"TypeError\")\n"),
        ],
        "main.ax.lang",
        "TypeError\n",
    ) { m.push(e); }

    // native tuple return consumed from compat
    if let Err(e) = expect_project(
        "dual-tuple-return",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn pair() -> tuple[int, str]:\n    return (7, \"seven\")\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import pair\nprint(pair()[0], pair()[1], len(pair()))\n"),
        ],
        "main.ax.lang",
        "7 seven 2\n",
    ) { m.push(e); }

    finish("dual-abi-ax015", m);
}

// ---------------------------------------------------------------- native i64 boundaries

fn expect_native_trap(tag: &str, body: &str) -> Result<(), String> {
    let src = format!("# archx: dialect=native, version=1\nfn main():\n{body}");
    match run_single(tag, &src) {
        Outcome::Ran { stdout, stderr, code } => {
            let combined = format!("{stdout}{stderr}").to_lowercase();
            if code == Some(101) && combined.contains("overflow") {
                Ok(())
            } else {
                Err(format!("[{tag}] expected clean exit-101 overflow trap, got exit={code:?} stdout={} stderr={}",
                    clip(&stdout, 500), clip(&stderr, 500)))
            }
        }
        Outcome::CompileError(e) => Err(format!("[{tag}] expected runnable native program trapping at runtime, got COMPILE-ERROR {e}")),
    }
}

#[test]
fn audit_native_i64_boundaries() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    // i64::MIN // -1 must be a checked trap, never a hardware SIGFPE / UB poison result.
    if let Err(e) = expect_native_trap("native-min-div-neg1", "    let x = -9223372036854775807 - 1\n    print(x // -1)\n") { m.push(e); }
    if let Err(e) = expect_native_trap("native-mul-overflow", "    print(9223372036854775807 * 2)\n") { m.push(e); }
    if let Err(e) = expect_native_trap("native-neg-min", "    let x = -9223372036854775807 - 1\n    print(-x)\n") { m.push(e); }
    // built.md claims checked i64 arithmetic: shift counts >= 64 trap, never wrap/poison.
    if let Err(e) = expect_native_trap("native-shift64", "    print(1 << 64)\n") { m.push(e); }
    if let Err(e) = expect_native_trap("native-shift-neg", "    print(1 << -1)\n") { m.push(e); }

    // oversized literal in native: documented E0202 compile rejection (or clean trap) — never silent wrap
    match run_single("native-biglit", "# archx: dialect=native, version=1\nfn main():\n    print(9223372036854775808)\n") {
        Outcome::CompileError(e) => {
            if !e.contains("E0202") {
                m.push(format!("[native-biglit] compile rejected but without E0202: {e}"));
            }
        }
        Outcome::Ran { code, .. } => {
            if code != Some(101) {
                m.push(format!("[native-biglit] oversized native literal ran with exit={code:?} (expected E0202 or trap 101)"));
            }
        }
    }

    // native float % : pinned to CPython floor-mod semantics (0.5). LIMITATIONS lists
    // native float %// as a specified divergence, so a failure here is classified there.
    match run_single("native-float-mod", "# archx: dialect=native, version=1\nfn main():\n    print(-7.5 % 2.0)\n    print(-7.5 // 2.0)\n") {
        Outcome::Ran { stdout, code, .. } if code == Some(0) && stdout == "0.5\n-4.0\n" => {}
        other => m.push(format!("[native-float-mod] expected cpython floor-mod \"0.5\\n-4.0\\n\", got {}", describe(&other))),
    }

    finish("native-i64-boundaries", m);
}

// ---------------------------------------------------------------- deliberate-contract xfails re-pinned

fn expect_compile_code(tag: &str, source: &str, code: &str) {
    match run_single(tag, source) {
        Outcome::CompileError(e) => assert!(e.contains(code), "AUDIT contract {tag}: expected {code} in diagnostic, got: {e}"),
        Outcome::Ran { stdout, stderr, code: run_code } => panic!(
            "AUDIT contract {tag}: expected compile rejection {code}, but program ran exit={run_code:?} stdout={stdout:?} stderr={stderr:?}"
        ),
    }
}

#[test]
fn audit_contract_xfails_090_091_093_102() {
    if !has_clang() { return; }
    // 090: sys.argv attribute form deliberately unsupported; std.sys.argv() is the API.
    expect_compile_code(
        "contract-sys-argv",
        "# archx: dialect=compat, version=1\nimport sys\nprint(len(sys.argv) > 0)\n",
        "E0402",
    );
    // 091: open() deliberately not bundled; std.fs is the API.
    expect_compile_code(
        "contract-open",
        "# archx: dialect=compat, version=1\nprint(open(\"nope.txt\"))\n",
        "E0502",
    );
    // 093: os module deliberately not bundled; std.fs/std.sys are the API.
    expect_compile_code(
        "contract-os",
        "# archx: dialect=compat, version=1\nimport os\nprint(os.getcwd())\n",
        "E0507",
    );
    // 102: type() prints bare Archx type names by contract (AX-060).
    match run_single(
        "contract-type-bare",
        "# archx: dialect=compat, version=1\nprint(type(1), type(1.0), type('s'), type([]), type({}), type(True))\n",
    ) {
        Outcome::Ran { stdout, code, .. } => {
            assert_eq!(code, Some(0));
            assert_eq!(stdout, "int float str list dict bool\n", "AUDIT contract 102: bare type() names changed");
        }
        Outcome::CompileError(e) => panic!("AUDIT contract 102: type() program failed to compile: {e}"),
    }
}
