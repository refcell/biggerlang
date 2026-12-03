use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn bl_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bl"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn cli_check_verify_audit_doc_fmt_on_all_three_showcases() {
    let root = repo_root();
    let showcases = [
        "examples/ringbuf/ringbuf.bl",
        "examples/ledger/ledger.bl",
        "examples/frame_parser/frame_parser.bl",
    ];

    for rel in showcases {
        let p = root.join(rel);

        // `bl check` (Tier-0, zero SMT)
        let out = Command::new(bl_bin())
            .args(["check", p.to_str().unwrap(), "--json"])
            .output()
            .expect("bl check");
        assert!(
            out.status.success(),
            "bl check failed for {rel}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("\"ok\":true"), "stdout: {stdout}");

        // `bl verify` (Tier-1 native SMT)
        let out = Command::new(bl_bin())
            .args(["verify", p.to_str().unwrap(), "--json"])
            .output()
            .expect("bl verify");
        assert!(
            out.status.success(),
            "bl verify failed for {rel}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("\"failed_vcs\":0"), "stdout: {stdout}");
        assert!(stdout.contains("\"unproved_vcs\":0"), "stdout: {stdout}");

        // `bl audit`
        let out = Command::new(bl_bin())
            .args(["audit", p.to_str().unwrap(), "--json"])
            .output()
            .expect("bl audit");
        assert!(out.status.success(), "bl audit failed for {rel}");

        // `bl doc --llm`
        let out = Command::new(bl_bin())
            .args(["doc", p.to_str().unwrap(), "--llm"])
            .output()
            .expect("bl doc --llm");
        assert!(out.status.success(), "bl doc --llm failed for {rel}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("# BiggerLang Package Interface:"));
    }

    // `bl fmt` produces idempotent output on ringbuf.bl
    let ring = root.join("examples/ringbuf/ringbuf.bl");
    let f1 = Command::new(bl_bin())
        .args(["fmt", ring.to_str().unwrap()])
        .output()
        .expect("bl fmt");
    assert!(f1.status.success());
    let tmp = std::env::temp_dir().join("bl_cli_fmt_check.bl");
    fs::write(&tmp, &f1.stdout).unwrap();
    let f2 = Command::new(bl_bin())
        .args(["fmt", tmp.to_str().unwrap(), "--check"])
        .output()
        .expect("bl fmt --check");
    assert!(f2.status.success(), "bl fmt output must be idempotent!");
}

#[test]
fn cli_test_mir_native_and_sim_check_replay() {
    let root = repo_root();
    let ring = root.join("examples/ringbuf/ringbuf.bl");
    let trace_path = std::env::temp_dir().join("bl_cli_ring_seed42.simtrace");

    // 1. Default Checked MIR interpreter test
    let out = Command::new(bl_bin())
        .args(["test", ring.to_str().unwrap()])
        .output()
        .expect("bl test");
    assert!(out.status.success(), "bl test failed");
    assert!(String::from_utf8_lossy(&out.stdout).contains("test ring_fifo ... ok"));

    // 2. Native C11 + cc compiled test binary
    let out = Command::new(bl_bin())
        .args(["test", ring.to_str().unwrap(), "--native"])
        .output()
        .expect("bl test --native");
    assert!(
        out.status.success(),
        "bl test --native failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("test ring_fifo ... ok"));

    // 3. Bit-for-bit Deterministic Sim `--sim --seed 42 --check --save-trace` + `--replay`
    let out = Command::new(bl_bin())
        .args([
            "test",
            ring.to_str().unwrap(),
            "--sim",
            "--seed",
            "42",
            "--check",
            "--save-trace",
            trace_path.to_str().unwrap(),
        ])
        .output()
        .expect("bl test --sim --check");
    assert!(
        out.status.success(),
        "bl test --sim --check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(trace_path.exists());

    let out = Command::new(bl_bin())
        .args([
            "test",
            ring.to_str().unwrap(),
            "--sim",
            "--replay",
            trace_path.to_str().unwrap(),
        ])
        .output()
        .expect("bl test --sim --replay");
    assert!(
        out.status.success(),
        "bl test --sim --replay failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("bit-exact match"));
}

#[test]
fn cli_build_release_verified_and_dependent_types_v013_json() {
    let tmp_dir = std::env::temp_dir().join("bl_cli_e2e_build");
    let _ = fs::create_dir_all(&tmp_dir);

    // 1. Verified executable program with R83 dependent types (`Fin[n]`, Π-types, Σ-types)
    let ok_src = r#"
type Fin[ghost n: usize] = usize where self < n;

pub struct Range {
    pub lo: usize,
    pub hi: usize where lo <= hi,
}

pub fn get(xs: [u64], i: Fin[xs.len]) -> (r: u64 where r == xs[i]) {
    xs[i]
}

pub fn main() -> i32 {
    let a: [u64; 3] = [10, 20, 30];
    let s: [u64] = a[0..3];
    let v = get(s, 2);
    let r = Range { lo: 1, hi: 5 };
    if v == 30 && r.hi - r.lo == 4 { 0 } else { 1 }
}
"#;
    let ok_file = tmp_dir.join("dep_main.bl");
    let ok_bin = tmp_dir.join("dep_main_bin");
    fs::write(&ok_file, ok_src).unwrap();

    let build_out = Command::new(bl_bin())
        .args([
            "build",
            ok_file.to_str().unwrap(),
            "--release",
            "--verified",
            "-o",
            ok_bin.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("bl build --release --verified");
    assert!(
        build_out.status.success(),
        "bl build --release --verified failed: {}{}",
        String::from_utf8_lossy(&build_out.stdout),
        String::from_utf8_lossy(&build_out.stderr)
    );
    let bjson = String::from_utf8_lossy(&build_out.stdout);
    assert!(bjson.contains("\"verified\":true"), "bjson: {bjson}");
    assert!(!bjson.contains("\"elided_checks\":0"), "expected certified elision: {bjson}");

    // Execute the compiled native macOS binary!
    let run_out = Command::new(&ok_bin).output().expect("run dep_main_bin");
    assert!(run_out.status.success(), "native dep_main_bin returned nonzero");

    // 2. Unverified dependent type violation MUST fail `bl verify --json` with V013 AND fail `bl build --release --verified` (R73)!
    let bad_src = r#"
type Fin[ghost n: usize] = usize where self < n;

pub fn get(xs: [u64], i: Fin[xs.len]) -> u64 {
    xs[i]
}

pub fn bad(xs: [u64]) -> u64 {
    get(xs, xs.len)
}
"#;
    let bad_file = tmp_dir.join("bad_fin.bl");
    fs::write(&bad_file, bad_src).unwrap();

    let v_out = Command::new(bl_bin())
        .args(["verify", bad_file.to_str().unwrap(), "--json"])
        .output()
        .expect("bl verify bad_fin");
    assert!(!v_out.status.success(), "bad_fin must fail verification");
    let vjson = String::from_utf8_lossy(&v_out.stdout);
    assert!(vjson.contains("\"code\":\"V013\""), "expected V013 JSON: {vjson}");

    let b_bad = Command::new(bl_bin())
        .args([
            "build",
            bad_file.to_str().unwrap(),
            "--release",
            "--verified",
            "-o",
            tmp_dir.join("bad_fin.o").to_str().unwrap(),
        ])
        .output()
        .expect("bl build --release --verified bad_fin");
    assert!(
        !b_bad.status.success(),
        "R73: --release --verified must refuse uncertified build"
    );
}
