//! AUDIT-ONLY differential tests (added by the Test/Audit AI; not part of the canonical
//! 472-test suite). Each case feeds the SAME source bytes to CPython and to `archx`
//! (compat dialect) and compares stdout + exit code byte-for-byte. Mismatches are
//! collected per test function and reported verbatim in the panic message (case name,
//! archx stdout/stderr/exit, CPython stdout/exit) so one failure never masks the rest.
//! Cases that are known documented gaps (AX-027 bigint boundary, minimal std.datetime,
//! raise-from, complex pow, \N{} escapes) are isolated in their own cases on purpose:
//! a red case here is EVIDENCE of a divergence, to be classified in the audit report,
//! not silently tolerated. Nothing here weakens or replaces any canonical test.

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
        if Path::new(&cc).is_file() {
            return true;
        }
    }
    if Command::new("clang")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return true;
    }
    if cfg!(windows) && Path::new(r"C:\Program Files\LLVM\bin\clang.exe").is_file() {
        return true;
    }
    false
}

fn python_cmd() -> Option<String> {
    for name in ["python3", "python"] {
        if Command::new(name)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return Some(name.to_string());
        }
    }
    None
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "archx-audit-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn exe_path(dir: &Path, stem: &str) -> PathBuf {
    let mut p = dir.join(stem);
    if cfg!(windows) {
        p.set_extension("exe");
    }
    p
}

fn norm(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}...[clipped]", s.chars().take(max).collect::<String>())
    }
}

enum ArchxOutcome {
    CompileError(String),
    Ran { stdout: String, stderr: String, code: Option<i32> },
}

fn run_archx(tag: &str, source: &str) -> ArchxOutcome {
    let dir = temp_dir(tag);
    let src = dir.join(format!("{tag}.archx.lang"));
    fs::write(&src, source).unwrap();
    let exe = exe_path(&dir, tag);
    let build = Command::new(archx())
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    if !build.status.success() || !exe.exists() {
        let _ = fs::remove_dir_all(&dir);
        return ArchxOutcome::CompileError(clip(
            &format!(
                "build-exit={:?} stderr={} stdout={}",
                build.status.code(),
                norm(&build.stderr),
                norm(&build.stdout)
            ),
            1200,
        ));
    }
    let out = Command::new(&exe).current_dir(&dir).output().unwrap();
    let r = ArchxOutcome::Ran {
        stdout: norm(&out.stdout),
        stderr: norm(&out.stderr),
        code: out.status.code(),
    };
    let _ = fs::remove_dir_all(&dir);
    r
}

fn run_python(tag: &str, source: &str) -> (String, String, Option<i32>) {
    let python = python_cmd().expect("audit: python not available");
    let dir = temp_dir(&format!("{tag}-py"));
    let py = dir.join(format!("{tag}.py"));
    fs::write(&py, source).unwrap();
    let out = Command::new(&python)
        .arg(&py)
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    (norm(&out.stdout), norm(&out.stderr), out.status.code())
}

/// Run one named case against both interpreters; push a verbatim mismatch entry on divergence.
fn check(mismatches: &mut Vec<String>, tag: &str, source: &str) {
    if python_cmd().is_none() {
        eprintln!("audit: skipping {tag}: no python");
        return;
    }
    let (py_out, py_err, py_code) = run_python(tag, source);
    if py_code != Some(0) {
        mismatches.push(format!(
            "[{tag}] AUDIT-CASE-INVALID: CPython reference itself exited {py_code:?}\n  source={}\n  py-stdout={}\n  py-stderr-tail={}",
            clip(source, 600),
            clip(&py_out, 600),
            clip(&py_err.chars().rev().take(600).collect::<String>().chars().rev().collect::<String>(), 600)
        ));
        return;
    }
    match run_archx(tag, source) {
        ArchxOutcome::CompileError(err) => {
            mismatches.push(format!(
                "[{tag}] COMPILE-ERROR (CPython stdout={})\n  archx: {err}",
                clip(&py_out, 800)
            ));
        }
        ArchxOutcome::Ran { stdout, stderr, code } => {
            if code != py_code || stdout != py_out {
                mismatches.push(format!(
                    "[{tag}] OUTPUT-DIFF exit archx={code:?} cpython={py_code:?}\n  archx-stdout={}\n  archx-stderr={}\n  cpython-stdout={}",
                    clip(&stdout, 1500),
                    clip(&stderr, 600),
                    clip(&py_out, 1500)
                ));
            }
        }
    }
}

fn finish(area: &str, mismatches: Vec<String>) {
    assert!(
        mismatches.is_empty(),
        "AUDIT {area}: {} case(s) diverged from CPython:\n{}",
        mismatches.len(),
        mismatches.join("\n---\n")
    );
}

fn compat(body: &str) -> String {
    format!("# archx: dialect=compat, version=1\n{body}")
}

// ---------------------------------------------------------------- numeric

#[test]
fn audit_numeric_i64_boundary_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    // AX-027 interim contract (canonical): crossing i64 from small ints traps instead of
    // growing. CPython grows. Isolated case: failure = PARTIAL evidence, not a surprise.
    check(&mut m, "i64-crossing", &compat(r#"
def main():
    try:
        print(9223372036854775807 + 1)
    except OverflowError:
        print("OverflowError")
    try:
        print(-9223372036854775807 - 2)
    except OverflowError:
        print("OverflowError-neg")
    try:
        print(abs(-9223372036854775808))
    except OverflowError:
        print("OverflowError-abs")
    try:
        x = -9223372036854775808
        print(-x)
    except OverflowError:
        print("OverflowError-neg-min")
main()
"#));
    check(&mut m, "int-float-beyond-i64", &compat(r#"
def main():
    print(int(1e30))
    print(int(-1e30))
    print(int(9.3e18))
    try:
        print(int(float("inf")))
    except OverflowError:
        print("OverflowError-inf")
main()
"#));
    finish("numeric-i64-boundary", m);
}

#[test]
fn audit_numeric_bigint_growth_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    check(&mut m, "bigint-growth", &compat(r#"
def main():
    print(2 ** 100 + 1)
    print(2 ** 100 * 3)
    print((10 ** 50) - (10 ** 49))
    print((2 ** 200) // (2 ** 100))
    print((2 ** 200) % 97)
    print(divmod(-(2 ** 100), 7))
    print((-(2 ** 100)) % 7)
    print((1 << 200) + (1 << 199))
    print(2 ** 100 == (1 << 100))
    print((10 ** 30) + 5)
    print(-(2 ** 63))
    print(2 ** 63 - 1)
main()
"#));
    check(&mut m, "bigint-negative-shift", &compat(r#"
def main():
    try:
        print(1 << -1)
    except ValueError:
        print("ValueError-shift-neg")
    try:
        print(8 >> -1)
    except ValueError:
        print("ValueError-rshift-neg")
    print((-(2 ** 100)) >> 10)
    print((-(2 ** 100)) << 3)
main()
"#));
    // AX-027 documented gap: bitwise ops on heap bigints rejected (E0401) instead of computing.
    check(&mut m, "bigint-bitwise", &compat(r#"
def main():
    print((2 ** 100) | 1)
    print(((2 ** 100) + 12345) & 255)
    print((2 ** 100) ^ 255)
    print(~(2 ** 100))
    print((-(2 ** 100)) | 0)
main()
"#));
    check(&mut m, "bigint-index-slice-intstr", &compat(r#"
def main():
    lst = [0, 1, 2, 3, 4]
    try:
        print(lst[2 ** 100])
    except IndexError:
        print("IndexError")
    print(lst[1:2 ** 100])
    print(int("1" + "0" * 30))
    print(int("9223372036854775808"))
main()
"#));
    finish("numeric-bigint-growth", m);
}

#[test]
fn audit_numeric_float_edges_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    check(&mut m, "float-edge2", &compat(r#"
def main():
    print(2.0 ** -1075)
    print(2.0 ** -1074)
    print(5e-324 / 2)
    print(5e-324 * 3)
    print(2.2250738585072014e-308 / 2)
    print(1e308 * 10)
    print(0.1 + 0.2)
    print(1 / 3, 2 / 3, 10 / 3)
    print((-2) ** -2, 2 ** -1, 10 ** -2)
    print(4 ** 0.5, 2 ** 0.5)
    print(round(0.125, 2), round(0.375, 2), round(998.5), round(999.5))
    print(round(1234.5678, 3), round(1234.5678, -2))
main()
"#));
    // CPython: negative float base to fractional power yields complex. LIMITATIONS says
    // complex results are missing. Isolated case.
    check(&mut m, "float-complex-pow", &compat(r#"
def main():
    print((-1.0) ** 0.5)
    print((-8.0) ** (1.0 / 3.0))
main()
"#));
    check(&mut m, "float-inf-nan-arith", &compat(r#"
def main():
    inf = float("inf")
    print(inf - inf != inf - inf)
    print(inf * 0.0 != inf * 0.0)
    print(1.0 / inf, -1.0 / inf)
    print(float("nan") + 1.0 != float("nan") + 1.0)
    print(abs(float("-inf")))
    print(min(3.0, 1.0), max(3.0, 1.0))
main()
"#));
    finish("numeric-float-edges", m);
}

// ---------------------------------------------------------------- strings / unicode

#[test]
fn audit_unicode_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    check(&mut m, "unicode-basics", &compat(r#"
def main():
    print(len("héllo"))
    print(len("𝄞𝄞"))
    print("héllo"[1], "héllo"[-1])
    print(len("é"))
    print("straße".upper())
    print("É".lower(), "ÄÖ".lower())
    print("hello world".title())
    print("é" > "e", "abc" < "abd")
main()
"#));
    // not-built.md: \N{...} named escapes not implemented (lexer).
    check(&mut m, "unicode-named-escape", &compat(r#"
def main():
    print("\N{LATIN SMALL LETTER E WITH ACUTE}")
main()
"#));
    check(&mut m, "unicode-int-digits", &compat(r#"
def main():
    print(int("٤٢"))
    print(int("１２"))
main()
"#));
    check(&mut m, "string-slicing-steps", &compat(r#"
def main():
    s = "abcdef"
    print(s[::-1], s[::2], s[1:5:2])
    print(s[-2:], s[:100], s[-100:])
    lst = [0, 1, 2, 3, 4]
    lst[::2] = [10, 12, 14]
    print(lst)
    print([1, 2, 3, 4, 5][::-2])
main()
"#));
    check(&mut m, "string-methods-more", &compat(r#"
def main():
    print("a,b,c".split(",", 1))
    print("  a  b ".split())
    print("abcabc".count("bc"))
    print("a=b=c".partition("="))
    print("hello".center(9, "-"))
    print("hello".startswith(("x", "he")))
    print("-".join(["a", "b"]))
    print("abc".endswith(("x", "bc")))
main()
"#));
    check(&mut m, "string-format-specs", &compat(r#"
def main():
    print(f"{3.14159:.2f}")
    print(f"{42:05d}")
    print(f"{255:#x}")
    print(f"{-42:05d}")
    print(f"{1.5:.3f}")
    print("%05d %.2f" % (42, 1.5))
main()
"#));
    check(&mut m, "string-repr-escape", &compat(r#"
def main():
    print(repr("a\nb"))
    print(repr("it's"))
    print("a\tb")
    print(str(3.0), str(True), str(None))
main()
"#));
    finish("unicode-strings", m);
}

// ---------------------------------------------------------------- collections

#[test]
fn audit_collections_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    check(&mut m, "sorted-reverse-key", &compat(r#"
def main():
    print(sorted([3, 1, 2], reverse=True))
    lst = [3, 1, 2]
    lst.sort(reverse=True)
    print(lst)
    print(sorted([-3, 1, -2], key=abs))
    print(sorted(["bb", "a", "ccc"], key=len))
main()
"#));
    check(&mut m, "list-insert-pop-remove", &compat(r#"
def main():
    lst = [1, 2, 3]
    lst.insert(100, 9)
    print(lst)
    lst.insert(-100, 0)
    print(lst)
    print(lst.pop(-1), lst.pop(0))
    try:
        lst.remove(999)
    except ValueError:
        print("ValueError-remove")
    try:
        [].pop()
    except IndexError:
        print("IndexError-pop-empty")
    try:
        [1].index(9)
    except ValueError:
        print("ValueError-index")
main()
"#));
    check(&mut m, "dict-more", &compat(r#"
def main():
    d = {}
    print(d.setdefault("a", 5), d.setdefault("a", 9))
    print(d)
    d2 = {"a": 1, "b": 2}
    print(d2.popitem())
    print(d2)
    del d["a"]
    d["a"] = 3
    print(list(d.keys()))
    print({"x": 1, "y": 2})
    print(sorted(d.items()))
main()
"#));
    check(&mut m, "set-ops-more", &compat(r#"
def main():
    print(sorted({1, 2} | {2, 3}))
    print(sorted({1, 2, 3} & {2, 3, 4}))
    print(sorted({1, 2, 3} - {2}))
    print(sorted({1, 2} ^ {2, 3}))
    print(1 in {1, 2}, 9 in {1, 2})
main()
"#));
    check(&mut m, "augassign-alias", &compat(r#"
def main():
    a = [1, 2]
    b = a
    b += [3]
    print(a, b)
    c = [1]
    d = c
    d *= 2
    print(c, d)
    s = "ab"
    t = s
    t += "x"
    print(s, t)
main()
"#));
    check(&mut m, "unpack-starred", &compat(r#"
def main():
    a, *b, c = [1, 2, 3, 4, 5]
    print(a, b, c)
    first, *rest = [1, 2]
    print(first, rest)
main()
"#));
    check(&mut m, "comprehension-scope", &compat(r#"
def main():
    i = 99
    lst = [i * i for i in range(4)]
    print(lst, i)
    print(sorted({k: k * k for k in range(3)}.items()))
    print([x for x in range(10) if x % 3 == 0])
    print(sum(x * x for x in range(5)))
main()
"#));
    finish("collections", m);
}

// ---------------------------------------------------------------- functions / exceptions / generators

#[test]
fn audit_functions_exceptions_generators_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    check(&mut m, "closure-late-binding", &compat(r#"
def main():
    fs = []
    for i in range(3):
        fs.append(lambda: i)
    print([f() for f in fs])
main()
"#));
    check(&mut m, "chained-compare-eval-once", &compat(r#"
calls = []
def g(v):
    calls.append(v)
    return v
def main():
    print(g(1) < g(2) < g(3))
    print(calls)
    print(g(5) < g(2) < g(9))
    print(calls)
main()
"#));
    check(&mut m, "finally-return-else", &compat(r#"
def f():
    try:
        return 1
    finally:
        print("fin")
def h():
    try:
        return 1
    finally:
        return 2
def k(x):
    try:
        if x == 1:
            raise ValueError("v")
        print("body")
    except ValueError:
        print("handler")
    else:
        print("else-branch")
    finally:
        print("finally-branch")
    return "normal"
def main():
    print(f())
    print(h())
    print(k(0))
    print(k(1))
main()
"#));
    check(&mut m, "exceptions-more", &compat(r#"
def main():
    try:
        1 // 0
    except (ValueError, ZeroDivisionError):
        print("caught-multi")
    try:
        int("x")
    except ValueError:
        print("caught-value")
    try:
        d = {"a": 1}
        print(d["missing"])
    except KeyError:
        print("caught-key")
    try:
        [1, 2][10]
    except IndexError:
        print("caught-index")
    print(str(ValueError("bad")))
    print(str(KeyError("k")))
main()
"#));
    // LIMITATIONS: custom exception classes are not wired into the builtin matcher.
    check(&mut m, "custom-exception-class", &compat(r#"
class Boom(Exception):
    pass
def main():
    try:
        raise Boom()
    except Boom:
        print("caught-boom")
    try:
        raise Boom()
    except Exception:
        print("caught-exception")
main()
"#));
    // LIMITATIONS: raise-from / chaining missing (canonical parser pins E0301 for raise-from).
    check(&mut m, "raise-from-chaining", &compat(r#"
def main():
    try:
        try:
            raise ValueError("inner")
        except ValueError as e:
            raise RuntimeError("outer") from e
    except RuntimeError as err:
        print("caught-runtime")
        print(err.__cause__ is not None)
main()
"#));
    check(&mut m, "generator-close-throw", &compat(r#"
def gen():
    try:
        yield 1
        yield 2
    finally:
        print("gen-cleanup")
def main():
    g = gen()
    print(next(g))
    g.close()
    print("after-close")
    print(list(gen()))
main()
"#));
    check(&mut m, "generator-return-stopvalue", &compat(r#"
def gen():
    yield 1
    return 99
def main():
    g = gen()
    print(next(g))
    try:
        next(g)
    except StopIteration:
        print("stopped")
    print(list(gen()))
    h = gen()
    print(next(h, None))
    print(next(h, None))
    print(next(h, None))
main()
"#));
    check(&mut m, "recursion-depth", &compat(r#"
def count(n):
    if n == 0:
        return 0
    return count(n - 1) + 1
def main():
    print(count(300))
    try:
        print(count(5000))
    except RecursionError:
        print("RecursionError")
main()
"#));
    check(&mut m, "identity-and-misc", &compat(r#"
def main():
    x = [1]
    y = x
    print(x is y, x is not y)
    print([] is [])
    print(None is None)
    print(1 is 1)
    print(bool(0), bool(1), bool(""), bool("x"), bool([]), bool([0]))
    print("a" in "abc", "" in "abc", "k" in {"k": 1})
main()
"#));
    finish("functions-exceptions-generators", m);
}

// ===== merged boundaries section (renamed helpers, single audit binary so cargo fail-fast cannot hide a file) =====

enum BOutcome {
    CompileError(String),
    Ran { stdout: String, stderr: String, code: Option<i32> },
}

fn run_b_file(tag: &str, dir: &Path, main_file: &str) -> BOutcome {
    let exe = exe_path(dir, tag);
    let build = Command::new(archx())
        .arg(dir.join(main_file))
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    if !build.status.success() || !exe.exists() {
        return BOutcome::CompileError(clip(
            &format!("build-exit={:?} stderr={} stdout={}", build.status.code(), norm(&build.stderr), norm(&build.stdout)),
            1400,
        ));
    }
    let out = Command::new(&exe).current_dir(dir).output().unwrap();
    BOutcome::Ran { stdout: norm(&out.stdout), stderr: norm(&out.stderr), code: out.status.code() }
}

fn run_b_single(tag: &str, source: &str) -> BOutcome {
    let dir = temp_dir(tag);
    let src = dir.join(format!("{tag}.archx.lang"));
    fs::write(&src, source).unwrap();
    let r = run_b_file(tag, &dir, &format!("{tag}.archx.lang"));
    let _ = fs::remove_dir_all(&dir);
    r
}

fn run_b_project(tag: &str, files: &[(&str, &str)], main_file: &str) -> BOutcome {
    let dir = temp_dir(tag);
    for (name, body) in files {
        fs::write(dir.join(name), body).unwrap();
    }
    let r = run_b_file(tag, &dir, main_file);
    let _ = fs::remove_dir_all(&dir);
    r
}


fn check_b(mismatches: &mut Vec<String>, tag: &str, source: &str) {
    if python_cmd().is_none() { eprintln!("audit: skipping {tag}: no python"); return; }
    let (py_out, py_err, py_code) = run_python(tag, source);
    if py_code != Some(0) {
        mismatches.push(format!("[{tag}] AUDIT-CASE-INVALID cpython-exit={py_code:?} py-stdout={} py-stderr-tail={}",
            clip(&py_out, 500), clip(&py_err, 800)));
        return;
    }
    match run_b_single(tag, source) {
        BOutcome::CompileError(err) => {
            mismatches.push(format!("[{tag}] COMPILE-ERROR (cpython-stdout={})\n  archx: {err}", clip(&py_out, 800)));
        }
        BOutcome::Ran { stdout, stderr, code } => {
            if code != py_code || stdout != py_out {
                mismatches.push(format!("[{tag}] OUTPUT-DIFF exit archx={code:?} cpython={py_code:?}\n  archx-stdout={}\n  archx-stderr={}\n  cpython-stdout={}",
                    clip(&stdout, 1200), clip(&stderr, 600), clip(&py_out, 1200)));
            }
        }
    }
}


fn describe_b(o: &BOutcome) -> String {
    match o {
        BOutcome::CompileError(e) => format!("COMPILE-ERROR {e}"),
        BOutcome::Ran { stdout, stderr, code } => format!("exit={code:?} stdout={} stderr={}", clip(stdout, 800), clip(stderr, 800)),
    }
}


// ---------------------------------------------------------------- std.datetime (minimal: date fields only)

#[test]
fn audit_datetime_minimal_vs_cpython() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    let hdr = "# archx: dialect=compat, version=1\n";
    check_b(&mut m, "dt-invalid-feb31", &format!(r#"{hdr}import datetime
def main():
    try:
        d = datetime.date(2020, 2, 31)
        print("accepted", d.year, d.month, d.day)
    except ValueError:
        print("ValueError")
main()
"#));
    check_b(&mut m, "dt-invalid-leap", &format!(r#"{hdr}import datetime
def main():
    try:
        d = datetime.date(2019, 2, 29)
        print("accepted", d.year, d.month, d.day)
    except ValueError:
        print("ValueError")
    print(datetime.date(2020, 2, 29).day)
main()
"#));
    check_b(&mut m, "dt-year-range", &format!(r#"{hdr}import datetime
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
    check_b(&mut m, "dt-isoformat-str", &format!(r#"{hdr}import datetime
def main():
    d = datetime.date(2020, 1, 5)
    print(d.isoformat())
    print(str(d))
main()
"#));
    check_b(&mut m, "dt-weekday-ordinal", &format!(r#"{hdr}import datetime
def main():
    d = datetime.date(2020, 1, 1)
    print(d.weekday())
    print(d.toordinal())
main()
"#));
    check_b(&mut m, "dt-compare-equal", &format!(r#"{hdr}import datetime
def main():
    a = datetime.date(2020, 1, 1)
    b = datetime.date(2020, 1, 1)
    print(a == b)
    print(a < datetime.date(2020, 1, 2))
    print(a == datetime.date(2020, 1, 2))
main()
"#));
    check_b(&mut m, "dt-fromisoformat-timedelta", &format!(r#"{hdr}import datetime
def main():
    d = datetime.date.fromisoformat("2020-01-31")
    print(d)
    print(d + datetime.timedelta(days=1))
main()
"#));
    check_b(&mut m, "dt-month-range-assert-type", &format!(r#"{hdr}import datetime
def main():
    try:
        d = datetime.date(2020, 13, 1)
        print("accepted", d.year, d.month, d.day)
    except ValueError:
        print("ValueError")
    except AssertionError:
        print("AssertionError")
main()
"#));
    finish("datetime-minimal", m);
}

// ---------------------------------------------------------------- AX-015 dual-ABI

fn expect_b_project(tag: &str, files: &[(&str, &str)], main_file: &str, expected: &str) -> Result<(), String> {
    match run_b_project(tag, files, main_file) {
        BOutcome::Ran { stdout, code, .. } if code == Some(0) && stdout == expected => Ok(()),
        other => Err(format!("[{tag}] expected exit=0 stdout={expected:?}\n  got {}", describe_b(&other))),
    }
}

#[test]
fn audit_dual_abi_ax015_vs_contract() {
    if !has_clang() { return; }
    let mut m = Vec::new();

    // compat caller, native list return (len/index/iterate must survive the bridge)
    if let Err(e) = expect_b_project(
        "dual-list",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn make() -> list[int]:\n    return [1, 2, 3]\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import make\nprint(len(make()))\nprint(make()[1])\ntotal = 0\nfor v in make():\n    total = total + v\nprint(total)\n"),
        ],
        "main.ax.lang",
        "3\n2\n6\n",
    ) { m.push(e); }

    // compat caller, native bool/float returns; pinned to CPython repr (True)
    if let Err(e) = expect_b_project(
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
    if let Err(e) = expect_b_project(
        "dual-bigint-to-native-int",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn inc(x: int) -> int:\n    return x + 1\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import inc\nprint(inc(2 ** 100))\n"),
        ],
        "main.ax.lang",
        "1267650600228229401496703205377\n",
    ) { m.push(e); }

    // compat bool is an int subtype in CPython: True + 1 == 2 across the bridge
    if let Err(e) = expect_b_project(
        "dual-bool-to-native-int",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn inc(x: int) -> int:\n    return x + 1\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import inc\nprint(inc(True))\n"),
        ],
        "main.ax.lang",
        "2\n",
    ) { m.push(e); }

    // type confusion across the bridge must be a catchable TypeError, never silent garbage
    if let Err(e) = expect_b_project(
        "dual-str-to-native-int",
        &[
            ("util.ax.lang", "# archx: dialect=native, version=1\npub fn inc(x: int) -> int:\n    return x + 1\n"),
            ("main.ax.lang", "# archx: dialect=compat, version=1\nfrom util import inc\ntry:\n    print(inc(\"hello\"))\nexcept TypeError:\n    print(\"TypeError\")\n"),
        ],
        "main.ax.lang",
        "TypeError\n",
    ) { m.push(e); }

    // native tuple return consumed from compat
    if let Err(e) = expect_b_project(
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

fn expect_b_native_trap(tag: &str, body: &str) -> Result<(), String> {
    let src = format!("# archx: dialect=native, version=1\nfn main():\n{body}");
    match run_b_single(tag, &src) {
        BOutcome::Ran { stdout, stderr, code } => {
            let combined = format!("{stdout}{stderr}").to_lowercase();
            if code == Some(101) && combined.contains("overflow") {
                Ok(())
            } else {
                Err(format!("[{tag}] expected clean exit-101 overflow trap, got exit={code:?} stdout={} stderr={}",
                    clip(&stdout, 500), clip(&stderr, 500)))
            }
        }
        BOutcome::CompileError(e) => Err(format!("[{tag}] expected runnable native program trapping at runtime, got COMPILE-ERROR {e}")),
    }
}

#[test]
fn audit_native_i64_boundaries() {
    if !has_clang() { return; }
    let mut m = Vec::new();
    // i64::MIN // -1 must be a checked trap, never a hardware SIGFPE / UB poison result.
    if let Err(e) = expect_b_native_trap("native-min-div-neg1", "    let x = -9223372036854775807 - 1\n    print(x // -1)\n") { m.push(e); }
    if let Err(e) = expect_b_native_trap("native-mul-overflow", "    print(9223372036854775807 * 2)\n") { m.push(e); }
    if let Err(e) = expect_b_native_trap("native-neg-min", "    let x = -9223372036854775807 - 1\n    print(-x)\n") { m.push(e); }
    // built.md claims checked i64 arithmetic: shift counts >= 64 trap, never wrap/poison.
    if let Err(e) = expect_b_native_trap("native-shift64", "    print(1 << 64)\n") { m.push(e); }
    if let Err(e) = expect_b_native_trap("native-shift-neg", "    print(1 << -1)\n") { m.push(e); }

    // oversized literal in native: documented E0202 compile rejection (or clean trap) — never silent wrap
    match run_b_single("native-biglit", "# archx: dialect=native, version=1\nfn main():\n    print(9223372036854775808)\n") {
        BOutcome::CompileError(e) => {
            if !e.contains("E0202") {
                m.push(format!("[native-biglit] compile rejected but without E0202: {e}"));
            }
        }
        BOutcome::Ran { code, .. } => {
            if code != Some(101) {
                m.push(format!("[native-biglit] oversized native literal ran with exit={code:?} (expected E0202 or trap 101)"));
            }
        }
    }

    // native float % : pinned to CPython floor-mod semantics (0.5). LIMITATIONS lists
    // native float %// as a specified divergence, so a failure here is classified there.
    match run_b_single("native-float-mod", "# archx: dialect=native, version=1\nfn main():\n    print(-7.5 % 2.0)\n    print(-7.5 // 2.0)\n") {
        BOutcome::Ran { stdout, code, .. } if code == Some(0) && stdout == "0.5\n-4.0\n" => {}
        other => m.push(format!("[native-float-mod] expected cpython floor-mod \"0.5\\n-4.0\\n\", got {}", describe_b(&other))),
    }

    finish("native-i64-boundaries", m);
}

// ---------------------------------------------------------------- deliberate-contract xfails re-pinned

fn expect_b_compile_code(tag: &str, source: &str, code: &str) {
    match run_b_single(tag, source) {
        BOutcome::CompileError(e) => assert!(e.contains(code), "AUDIT contract {tag}: expected {code} in diagnostic, got: {e}"),
        BOutcome::Ran { stdout, stderr, code: run_code } => panic!(
            "AUDIT contract {tag}: expected compile rejection {code}, but program ran exit={run_code:?} stdout={stdout:?} stderr={stderr:?}"
        ),
    }
}

#[test]
fn audit_contract_xfails_090_091_093_102() {
    if !has_clang() { return; }
    // 090: sys.argv attribute form deliberately unsupported; std.sys.argv() is the API.
    expect_b_compile_code(
        "contract-sys-argv",
        "# archx: dialect=compat, version=1\nimport sys\nprint(len(sys.argv) > 0)\n",
        "E0402",
    );
    // 091: open() deliberately not bundled; std.fs is the API.
    expect_b_compile_code(
        "contract-open",
        "# archx: dialect=compat, version=1\nprint(open(\"nope.txt\"))\n",
        "E0502",
    );
    // 093: os module deliberately not bundled; std.fs/std.sys are the API.
    expect_b_compile_code(
        "contract-os",
        "# archx: dialect=compat, version=1\nimport os\nprint(os.getcwd())\n",
        "E0507",
    );
    // 102: type() prints bare Archx type names by contract (AX-060).
    match run_b_single(
        "contract-type-bare",
        "# archx: dialect=compat, version=1\nprint(type(1), type(1.0), type('s'), type([]), type({}), type(True))\n",
    ) {
        BOutcome::Ran { stdout, code, .. } => {
            assert_eq!(code, Some(0));
            assert_eq!(stdout, "int float str list dict bool\n", "AUDIT contract 102: bare type() names changed");
        }
        BOutcome::CompileError(e) => panic!("AUDIT contract 102: type() program failed to compile: {e}"),
    }
}
