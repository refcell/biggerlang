use bl_ast::FnKind;
use bl_codegen::{compile_to_binary, emit_c, CodegenOptions};
use bl_diag::{DiagBag, Diagnostic, SourceMap};
use bl_fmt::format_source;
use bl_hir::{load_package_from_path, Package};
use bl_mir::{lower_package, CheckKind, Interpreter, MirProgram};
use bl_parser::ParseOptions;
use bl_sim::{
    check_sim_determinism, fnv1a64, replay_simtrace_text, run_sim_test, FaultConfig, SimOutcome,
};
use bl_typeck::{check_package, CheckSummary};
use bl_verify::{verify_program, VerifyReport};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

const VERSION: &str = "0.1.0";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "-V" | "--version" | "version" => {
            println!("bl {VERSION}");
            ExitCode::SUCCESS
        }
        "-h" | "--help" | "help" => {
            print_help();
            ExitCode::SUCCESS
        }
        "check" => cmd_check(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "test" => cmd_test(&args[1..]),
        "fmt" => cmd_fmt(&args[1..]),
        "audit" => cmd_audit(&args[1..]),
        "doc" => cmd_doc(&args[1..]),
        "fix" => cmd_fix(&args[1..]),
        other => {
            eprintln!("error: unknown subcommand '{other}'\n");
            print_help();
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "bl {VERSION} — BiggerLang v0.1 compiler, formal verifier & deterministic simulator

USAGE:
  bl check  <path> [--json] [--std]
  bl verify <path> [--json] [--std]
  bl build  <path> [--release] [--verified] [-o <out>] [--emit-c] [--obj] [--json]
  bl test   <path> [--native] [--sim] [--seed <N>] [--check] [--chaos]
                   [--save-trace <file>] [--replay <file>] [--json]
  bl fmt    <path> [--check] [--write] [--json]
  bl audit  <path> [--json]
  bl doc    <path> [--llm]
  bl fix    <path> [--apply] [--json]
  bl --version | --help"
    );
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = args[i].strip_prefix(&format!("{flag}=")) {
            return Some(v.to_string());
        }
        i += 1;
    }
    None
}

fn positional_path(args: &[String]) -> PathBuf {
    let flags_with_val = ["-o", "--output", "--seed", "--save-trace", "--replay", "--cc"];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if flags_with_val.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        return PathBuf::from(a);
    }
    PathBuf::from(".")
}

fn emit_diags(diags: &[Diagnostic], sm: &SourceMap, json: bool) {
    for d in diags {
        if json {
            println!("{}", d.to_json(sm));
        } else {
            eprintln!("{}", d.render(sm));
        }
    }
}

fn load_and_tier0(
    path: &Path,
    is_std: bool,
    json: bool,
) -> Result<(SourceMap, Package, CheckSummary), ExitCode> {
    let mut sm = SourceMap::new();
    let mut diags = DiagBag::new();
    let Some(pkg) = load_package_from_path(path, &mut sm, is_std, &mut diags) else {
        diags.sort_deterministic();
        emit_diags(&diags.into_vec(), &sm, json);
        return Err(ExitCode::from(1));
    };
    let summary = check_package(&pkg, &mut diags);
    if !diags.is_empty() {
        emit_diags(&diags.into_vec(), &sm, json);
        return Err(ExitCode::from(1));
    }
    Ok((sm, pkg, summary))
}

fn source_map_hash(sm: &SourceMap) -> u64 {
    let mut buf = Vec::new();
    for f in sm.files() {
        buf.extend_from_slice(f.name.as_bytes());
        buf.push(0);
        buf.extend_from_slice(f.source.as_bytes());
        buf.push(0);
    }
    fnv1a64(&buf)
}

fn cmd_check(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let json = has_flag(args, "--json");
    let is_std = has_flag(args, "--std");
    let start = Instant::now();
    match load_and_tier0(&path, is_std, json) {
        Ok((_, pkg, _)) => {
            if json {
                println!(
                    "{{\"v\":1,\"ok\":true,\"command\":\"check\",\"pkg\":{},\"elapsed_ms\":{}}}",
                    json_str(&pkg.name),
                    start.elapsed().as_millis()
                );
            } else {
                println!(
                    "checked {} ({} functions, {} structs) in {}ms (Tier-0, zero SMT)",
                    pkg.name,
                    pkg.funcs.len(),
                    pkg.structs.len(),
                    start.elapsed().as_millis()
                );
            }
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn cmd_verify(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let json = has_flag(args, "--json");
    let is_std = has_flag(args, "--std");
    let start = Instant::now();
    let (sm, pkg, _) = match load_and_tier0(&path, is_std, json) {
        Ok(v) => v,
        Err(code) => return code,
    };

    let mir = lower_package(&pkg);
    let mut diags = DiagBag::new();
    let report = verify_program(&mir, &mut diags);
    let ds = diags.into_vec();
    if !ds.is_empty() || report.failed_vcs > 0 || report.unproved_vcs > 0 {
        emit_diags(&ds, &sm, json);
        if !json {
            eprintln!(
                "verification failed for {}: {}/{} VCs proved ({} failed, {} unproved) in {}ms",
                pkg.name,
                report.proved_vcs,
                report.total_vcs,
                report.failed_vcs,
                report.unproved_vcs,
                start.elapsed().as_millis()
            );
        }
        return ExitCode::from(1);
    }

    if json {
        println!(
            "{{\"v\":1,\"ok\":true,\"command\":\"verify\",\"pkg\":{},\"total_vcs\":{},\"proved_vcs\":{},\"failed_vcs\":0,\"unproved_vcs\":0,\"elapsed_ms\":{}}}",
            json_str(&pkg.name),
            report.total_vcs,
            report.proved_vcs,
            start.elapsed().as_millis()
        );
    } else {
        println!(
            "verified {}: {}/{} VCs proved (0 failed, 0 unproved) in {}ms",
            pkg.name,
            report.proved_vcs,
            report.total_vcs,
            start.elapsed().as_millis()
        );
    }
    ExitCode::SUCCESS
}

fn cmd_build(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let json = has_flag(args, "--json");
    let is_std = has_flag(args, "--std");
    let release = has_flag(args, "--release");
    let verified = has_flag(args, "--verified");
    let emit_c_only = has_flag(args, "--emit-c");
    let force_obj = has_flag(args, "--obj");
    let cc = flag_value(args, "--cc").unwrap_or_else(|| "cc".to_string());
    let start = Instant::now();

    let (sm, pkg, _) = match load_and_tier0(&path, is_std, json) {
        Ok(v) => v,
        Err(code) => return code,
    };

    let mir = lower_package(&pkg);

    // R73: Certified check erasure happens ONLY in `bl build --release --verified`
    // and ONLY if the entire closed obligation graph is 100% certified!
    let cert_report: Option<VerifyReport> = if verified {
        let mut vdiags = DiagBag::new();
        let rep = verify_program(&mir, &mut vdiags);
        let ds = vdiags.into_vec();
        if !ds.is_empty() || rep.failed_vcs > 0 || rep.unproved_vcs > 0 {
            emit_diags(&ds, &sm, json);
            if !json {
                eprintln!(
                    "error: --verified build refused: {}/{} VCs proved ({} failed, {} unproved); no partial erasure permitted (R73)",
                    rep.proved_vcs, rep.total_vcs, rep.failed_vcs, rep.unproved_vcs
                );
            }
            return ExitCode::from(1);
        }
        Some(rep)
    } else {
        None
    };

    let has_main = pkg
        .lookup_fn("main")
        .is_some_and(|f| f.params.is_empty() && f.body.is_some());
    let object_only = force_obj || !has_main;

    let opts = CodegenOptions {
        release,
        verified: release && verified,
        emit_test_runner: false,
        object_only,
        cc,
    };

    if emit_c_only {
        match emit_c(&mir, cert_report.as_ref().map(|r| &r.cert), &opts) {
            Ok(out) => {
                print!("{}", out.c_source);
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("codegen error: {e}");
                return ExitCode::from(1);
            }
        }
    }

    let out_path = flag_value(args, "-o")
        .or_else(|| flag_value(args, "--output"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if object_only {
                PathBuf::from(format!("{}.o", pkg.name))
            } else {
                PathBuf::from(&pkg.name)
            }
        });

    match compile_to_binary(&mir, cert_report.as_ref().map(|r| &r.cert), &opts, &out_path) {
        Ok(art) => {
            if json {
                println!(
                    "{{\"v\":1,\"ok\":true,\"command\":\"build\",\"pkg\":{},\"output\":{},\"release\":{},\"verified\":{},\"total_checks\":{},\"elided_checks\":{},\"elapsed_ms\":{}}}",
                    json_str(&pkg.name),
                    json_str(&art.output_path.display().to_string()),
                    release,
                    release && verified,
                    art.total_checks,
                    art.elided_checks,
                    start.elapsed().as_millis()
                );
            } else {
                let mode = if release && verified {
                    "release+verified"
                } else if release {
                    "release"
                } else {
                    "debug"
                };
                println!(
                    "built {} -> {} ({mode}, checks: {}/{} elided) in {}ms",
                    pkg.name,
                    art.output_path.display(),
                    art.elided_checks,
                    art.total_checks,
                    start.elapsed().as_millis()
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            if json {
                println!("{{\"v\":1,\"ok\":false,\"error\":{}}}", json_str(&e));
            } else {
                eprintln!("build error: {e}");
            }
            ExitCode::from(1)
        }
    }
}

fn cmd_test(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let json = has_flag(args, "--json");
    let is_std = has_flag(args, "--std");
    let sim = has_flag(args, "--sim");
    let native = has_flag(args, "--native");
    let check_det = has_flag(args, "--check");
    let chaos = has_flag(args, "--chaos");
    let seed: u64 = flag_value(args, "--seed")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(1);
    let save_trace = flag_value(args, "--save-trace").map(PathBuf::from);
    let replay_file = flag_value(args, "--replay").map(PathBuf::from);

    let (sm, pkg, _) = match load_and_tier0(&path, is_std, json) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let mir = lower_package(&pkg);

    let test_fns: Vec<String> = pkg
        .funcs
        .iter()
        .filter(|f| f.is_test && f.body.is_some())
        .map(|f| f.key.clone())
        .collect();

    // 1. `--sim --replay <file>` (D14 bit-exact replay).
    if let Some(rf) = replay_file {
        let text = match fs::read_to_string(&rf) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("failed to read simtrace {}: {e}", rf.display());
                return ExitCode::from(1);
            }
        };
        let faults = if chaos {
            FaultConfig::chaos()
        } else {
            FaultConfig::default()
        };
        return match replay_simtrace_text(&pkg, &mir, &text, faults) {
            Ok(res) => {
                if json {
                    println!(
                        "{{\"v\":1,\"ok\":true,\"mode\":\"sim-replay\",\"test\":{},\"seed\":{},\"trace_hash\":\"{:016x}\"}}",
                        json_str(&res.test_id),
                        res.seed,
                        res.trace_hash
                    );
                } else {
                    println!(
                        "replayed {} (seed {}) ... bit-exact match (hash {:016x})",
                        res.test_id, res.seed, res.trace_hash
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("replay failed: {e}");
                ExitCode::from(1)
            }
        };
    }

    // 2. Native C11 compiled test runner (`bl test --native`).
    if native {
        let tmp_bin = env::temp_dir().join(format!(
            "bl_native_test_{}_{}",
            pkg.name,
            std::process::id()
        ));
        let opts = CodegenOptions {
            release: false,
            verified: false,
            emit_test_runner: true,
            object_only: false,
            cc: flag_value(args, "--cc").unwrap_or_else(|| "cc".into()),
        };
        if let Err(e) = compile_to_binary(&mir, None, &opts, &tmp_bin) {
            eprintln!("native test build failed: {e}");
            return ExitCode::from(1);
        }
        let status = Command::new(&tmp_bin).status();
        let _ = fs::remove_file(&tmp_bin);
        return match status {
            Ok(s) if s.success() => ExitCode::SUCCESS,
            Ok(s) => {
                eprintln!("native test binary exited with status {s}");
                ExitCode::from(1)
            }
            Err(e) => {
                eprintln!("failed to run native test binary: {e}");
                ExitCode::from(1)
            }
        };
    }

    // 3. Bit-for-bit Deterministic Simulation (`bl test --sim`, D1–D15).
    if sim {
        let src_hash = source_map_hash(&sm);
        let faults = if chaos {
            FaultConfig::chaos()
        } else {
            FaultConfig::default()
        };
        let mut passed = 0usize;
        let mut failed = 0usize;
        for name in &test_fns {
            let res = if check_det {
                match check_sim_determinism(&pkg, &mir, name, seed, src_hash, faults) {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("sim {name} ... NONDETERMINISM: {e}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                run_sim_test(&pkg, &mir, name, seed, src_hash, faults)
            };

            if let Some(tf) = &save_trace {
                if let Err(e) = fs::write(tf, res.trace.to_text()) {
                    eprintln!("failed to write simtrace {}: {e}", tf.display());
                    return ExitCode::from(1);
                }
            }

            match &res.outcome {
                SimOutcome::Passed => {
                    passed += 1;
                    if !json {
                        println!(
                            "sim {} (seed {}, t={}, hash {:016x}) ... ok",
                            name, seed, res.virtual_time_end, res.trace_hash
                        );
                    }
                }
                SimOutcome::SimulationTrap {
                    job_ordinal,
                    span,
                    message,
                } => {
                    failed += 1;
                    eprintln!(
                        "sim {} (seed {}) ... simulation_trap(job={}, span={}..{}): {}",
                        name, seed, job_ordinal, span.start, span.end, message
                    );
                }
                SimOutcome::Failed(msg) => {
                    failed += 1;
                    eprintln!("sim {} (seed {}) ... FAILED: {}", name, seed, msg);
                }
            }
        }
        if json {
            println!(
                "{{\"v\":1,\"ok\":{},\"mode\":\"sim\",\"seed\":{},\"check\":{},\"passed\":{},\"failed\":{}}}",
                failed == 0,
                seed,
                check_det,
                passed,
                failed
            );
        } else {
            println!("sim result: {passed} passed, {failed} failed (seed {seed})");
        }
        return if failed == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }

    // 4. Default Checked MIR Interpreter test run (`bl test`).
    let mut passed = 0usize;
    let mut failed = 0usize;
    for name in &test_fns {
        let mut interp = Interpreter::new(&pkg);
        match interp.run_test(name) {
            Ok(_) => {
                passed += 1;
                if !json {
                    println!("test {name} ... ok");
                }
            }
            Err(e) => {
                failed += 1;
                eprintln!("test {name} ... FAILED: {e}");
            }
        }
    }
    if json {
        println!(
            "{{\"v\":1,\"ok\":{},\"mode\":\"mir\",\"passed\":{},\"failed\":{}}}",
            failed == 0,
            passed,
            failed
        );
    } else {
        println!("test result: {passed} passed, {failed} failed");
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn collect_bl_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    if path.is_dir() {
        let mut files = Vec::new();
        let entries = fs::read_dir(path).map_err(|e| format!("read_dir {}: {e}", path.display()))?;
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("bl") {
                files.push(p);
            }
        }
        files.sort();
        return Ok(files);
    }
    Err(format!("path not found: {}", path.display()))
}

fn cmd_fmt(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let check_only = has_flag(args, "--check");
    let write_back = has_flag(args, "--write");
    let json = has_flag(args, "--json");

    let files = match collect_bl_files(&path) {
        Ok(f) if !f.is_empty() => f,
        Ok(_) => {
            eprintln!("no .bl files found at {}", path.display());
            return ExitCode::from(1);
        }
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let mut sm = SourceMap::new();
    let mut dirty = false;
    let mut all_diags = Vec::new();

    for fpath in &files {
        let src = match fs::read_to_string(fpath) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("failed to read {}: {e}", fpath.display());
                return ExitCode::from(1);
            }
        };
        let fid = sm.add_file(fpath.display().to_string(), src.clone());
        match format_source(&src, fid, ParseOptions::default()) {
            Ok(res) => {
                all_diags.extend(res.diagnostics);
                if check_only {
                    if res.formatted != src {
                        dirty = true;
                        if !json {
                            eprintln!("unformatted: {}", fpath.display());
                        }
                    }
                } else if write_back {
                    if res.formatted != src {
                        if let Err(e) = fs::write(fpath, &res.formatted) {
                            eprintln!("failed to write {}: {e}", fpath.display());
                            return ExitCode::from(1);
                        }
                    }
                } else {
                    print!("{}", res.formatted);
                }
            }
            Err(d) => {
                all_diags.push(d);
            }
        }
    }

    if !all_diags.is_empty() {
        emit_diags(&all_diags, &sm, json);
        return ExitCode::from(1);
    }

    if check_only && dirty {
        if json {
            println!("{{\"v\":1,\"ok\":false,\"command\":\"fmt\",\"formatted\":false}}");
        }
        return ExitCode::from(1);
    }

    if json && (check_only || write_back) {
        println!("{{\"v\":1,\"ok\":true,\"command\":\"fmt\",\"files\":{}}}", files.len());
    }
    ExitCode::SUCCESS
}

fn cmd_audit(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let json = has_flag(args, "--json");
    let is_std = has_flag(args, "--std");

    let (sm, pkg, summary) = match load_and_tier0(&path, is_std, json) {
        Ok(v) => v,
        Err(code) => return code,
    };

    // Run Tier-1 verification to determine proof status of every `.expect("why")`!
    let mir = lower_package(&pkg);
    let mut vdiags = DiagBag::new();
    let vreport = verify_program(&mir, &mut vdiags);

    let mut expect_rows = Vec::new();
    for ex in &summary.expect_sites {
        let proved = mir
            .check_id_at(ex.span, CheckKind::Expect)
            .is_some_and(|cid| vreport.cert.is_check_certified(cid));
        let (file, line) = sm
            .get(ex.span.file)
            .map(|sf| (sf.name.clone(), sf.line_col(ex.span.start).line))
            .unwrap_or_else(|| ("<unknown>".into(), 1));
        expect_rows.push((ex.fn_name.clone(), file, line, ex.reason.clone(), proved));
    }

    let cap_fns: Vec<(String, Vec<String>)> = pkg
        .funcs
        .iter()
        .filter_map(|f| {
            let caps: Vec<String> = f
                .params
                .iter()
                .filter(|p| p.mode == bl_ast::Mode::Cap)
                .map(|p| format!("{}: {}", p.name, p.ty.display()))
                .collect();
            if caps.is_empty() {
                None
            } else {
                Some((f.key.clone(), caps))
            }
        })
        .collect();

    if json {
        let mut out = String::new();
        out.push_str(&format!(
            "{{\"v\":1,\"pkg\":{},\"trusted\":[",
            json_str(&pkg.name)
        ));
        for (i, (name, _)) in summary.trusted_items.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_str(name));
        }
        out.push_str("],\"expects\":[");
        for (i, (fn_name, file, line, reason, proved)) in expect_rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"fn\":{},\"file\":{},\"line\":{},\"reason\":{},\"proved\":{}}}",
                json_str(fn_name),
                json_str(file),
                line,
                json_str(reason),
                proved
            ));
        }
        out.push_str("],\"caps\":[");
        for (i, cname) in pkg.caps.keys().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_str(cname));
        }
        out.push_str("],\"cap_fns\":[");
        for (i, (fk, caps)) in cap_fns.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let cstr: Vec<String> = caps.iter().map(|c| json_str(c)).collect();
            out.push_str(&format!(
                "{{\"fn\":{},\"caps\":[{}]}}",
                json_str(fk),
                cstr.join(",")
            ));
        }
        out.push_str("]}");
        println!("{out}");
    } else {
        println!("=== Audit: {} ===", pkg.name);
        println!("@trusted items: {}", summary.trusted_items.len());
        for (name, _) in &summary.trusted_items {
            println!("  - {name}");
        }
        println!(".expect() sites: {}", expect_rows.len());
        for (fn_name, file, line, reason, proved) in &expect_rows {
            let status = if *proved { "proved" } else { "unproved" };
            println!("  - {file}:{line} in {fn_name}: \"{reason}\" [{status}]");
        }
        println!("capabilities declared: {}", pkg.caps.len());
        for cname in pkg.caps.keys() {
            println!("  - cap {cname}");
        }
        println!("cap-taking functions: {}", cap_fns.len());
        for (fk, caps) in &cap_fns {
            println!("  - {fk}({})", caps.join(", "));
        }
        let max_stack = summary.stack_frame_bytes.values().copied().max().unwrap_or(0);
        println!("max static frame size: {max_stack} bytes");
    }

    ExitCode::SUCCESS
}

fn cmd_doc(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let _llm = has_flag(args, "--llm");
    let is_std = has_flag(args, "--std");

    let (_, pkg, _) = match load_and_tier0(&path, is_std, false) {
        Ok(v) => v,
        Err(code) => return code,
    };

    println!("# BiggerLang Package Interface: {}", pkg.name);
    println!("{}", pkg.to_blmeta());

    // Also render compact public signatures with dependent `where` clauses & contracts.
    for f in &pkg.funcs {
        if !f.is_pub {
            continue;
        }
        let mut params = Vec::new();
        for p in &f.params {
            let mode = match p.mode {
                bl_ast::Mode::In => "",
                bl_ast::Mode::Inout => "inout ",
                bl_ast::Mode::Take => "take ",
                bl_ast::Mode::Cap => "cap ",
            };
            let wh = p
                .where_clause
                .as_ref()
                .map(|w| format!(" where {}", bl_hir::expr_compact(w)))
                .unwrap_or_default();
            params.push(format!("{mode}{}: {}{wh}", p.name, p.ty.display()));
        }
        let ret_str = if let Some(b) = &f.ret.binder {
            let wh = f
                .ret
                .where_clause
                .as_ref()
                .map(|w| format!(" where {}", bl_hir::expr_compact(w)))
                .unwrap_or_default();
            format!("({b}: {}{wh})", f.ret.ty.display())
        } else if let Some(w) = &f.ret.where_clause {
            format!("{} where {}", f.ret.ty.display(), bl_hir::expr_compact(w))
        } else {
            f.ret.ty.display()
        };
        let kw = if f.kind == FnKind::Ghost {
            "pub ghost fn"
        } else {
            "pub fn"
        };
        println!("{kw} {}({}) -> {ret_str}", f.key, params.join(", "));
        for cl in &f.clauses {
            let kw = match cl.kind {
                bl_ast::ClauseKind::Requires => "requires",
                bl_ast::ClauseKind::Ensures => "ensures",
                bl_ast::ClauseKind::EnsuresErr => "ensures err",
                bl_ast::ClauseKind::Decreases => "decreases",
            };
            println!("  {kw} {}", bl_hir::expr_compact(&cl.expr));
        }
    }

    ExitCode::SUCCESS
}

fn cmd_fix(args: &[String]) -> ExitCode {
    let path = positional_path(args);
    let apply = has_flag(args, "--apply");
    let json = has_flag(args, "--json");
    let is_std = has_flag(args, "--std");

    let mut sm = SourceMap::new();
    let mut diags = DiagBag::new();
    if let Some(pkg) = load_package_from_path(&path, &mut sm, is_std, &mut diags) {
        check_package(&pkg, &mut diags);
        if diags.is_empty() {
            let mir = lower_package(&pkg);
            verify_program(&mir, &mut diags);
        }
    }
    diags.sort_deterministic();
    let ds = diags.into_vec();

    let mut fix_count = 0usize;
    let mut applied = 0usize;

    for d in &ds {
        for fix in &d.fixes {
            fix_count += 1;
            if json {
                println!(
                    "{{\"v\":1,\"code\":{},\"op\":{},\"text\":{}}}",
                    json_str(&d.code),
                    json_str(&fix.op),
                    json_str(&fix.text)
                );
            } else {
                let loc = sm
                    .get(d.span.file)
                    .map(|sf| format!("{}:{}", sf.name, sf.line_col(d.span.start).line))
                    .unwrap_or_else(|| "<unknown>".into());
                println!("[{}] {loc}: {} -> `{}`", d.code, fix.op, fix.text);
            }

            if apply && fix.op == "replace_token" {
                if let Some(sf) = sm.get(d.span.file) {
                    let s = d.span.start as usize;
                    let e = d.span.end as usize;
                    if s <= e && e <= sf.source.len() {
                        let mut updated = String::new();
                        updated.push_str(&sf.source[..s]);
                        updated.push_str(&fix.text);
                        updated.push_str(&sf.source[e..]);
                        if fs::write(&sf.name, updated).is_ok() {
                            applied += 1;
                        }
                    }
                }
            }
        }
    }

    if !json {
        if fix_count == 0 {
            println!("no machine-applicable fixes found");
        } else if apply {
            println!("applied {applied}/{fix_count} fixes");
        }
    }
    ExitCode::SUCCESS
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[allow(dead_code)]
fn _keep_mir_import(_: &MirProgram) {}
