use bl_diag::{DiagBag, Diagnostic, FileId};
use bl_hir::resolve_package;
use bl_mir::{lower_package, Interpreter};
use bl_parser::{parse_file, ParseOptions};
use bl_typeck::check_package;
use bl_verify::verify_program;
use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Full pipeline: lex -> parse -> resolve -> Tier-0 typeck -> Checked MIR -> native SMT verify.
/// Returns diagnostics sorted in deterministic source order.
fn full_pipeline(src: &str) -> Vec<Diagnostic> {
    let mut diags = DiagBag::new();
    let ast = match parse_file(src, FileId(0), ParseOptions::default()) {
        Ok(f) => f,
        Err(d) => return vec![d],
    };
    let pkg = resolve_package("conformance", vec![(FileId(0), ast)], false, &mut diags);
    let _ = check_package(&pkg, &mut diags);
    if !diags.is_empty() {
        return diags.into_vec();
    }
    let mir = lower_package(&pkg);
    let _rep = verify_program(&mir, &mut diags);
    diags.into_vec()
}

#[test]
fn conformance_gate_verifies_all_three_unmodified_showcases_with_zero_unproved() {
    let root = repo_root();
    for rel in [
        "examples/ringbuf/ringbuf.bl",
        "examples/ledger/ledger.bl",
        "examples/frame_parser/frame_parser.bl",
    ] {
        let src = fs::read_to_string(root.join(rel)).unwrap();
        let mut diags = DiagBag::new();
        let ast = parse_file(&src, FileId(0), ParseOptions::default()).unwrap();
        let pkg = resolve_package(rel, vec![(FileId(0), ast)], false, &mut diags);
        let _ = check_package(&pkg, &mut diags);
        assert!(diags.is_empty(), "{rel} Tier-0 failed: {diags:?}");
        let mir = lower_package(&pkg);
        let rep = verify_program(&mir, &mut diags);
        assert!(
            diags.is_empty() && rep.unproved_vcs == 0 && rep.failed_vcs == 0,
            "{rel} verification failed ({rep:?}): {diags:?}"
        );
        assert!(rep.proved_vcs > 0, "{rel} should prove > 0 VCs");

        // Run all `@test` functions in Checked MIR interpreter!
        for f in &pkg.funcs {
            if f.is_test {
                let mut interp = Interpreter::new(&pkg);
                interp
                    .run_test(&f.key)
                    .unwrap_or_else(|e| panic!("@test {} failed: {e}", f.key));
            }
        }
    }
}

#[test]
fn conformance_gate_all_23_mutants_m01_through_m23() {
    let root = repo_root();
    let ringbuf = fs::read_to_string(root.join("examples/ringbuf/ringbuf.bl")).unwrap();
    let ledger = fs::read_to_string(root.join("examples/ledger/ledger.bl")).unwrap();
    let parser = fs::read_to_string(root.join("examples/frame_parser/frame_parser.bl")).unwrap();

    let mutants: Vec<(&str, String, &str)> = vec![
        // M01: 9a Cap bound -> <= 4_294_967_295 => V004
        (
            "M01",
            ringbuf.replace("<= 1_048_576", "<= 4_294_967_295"),
            "V004",
        ),
        // M02: 9a swap the first two ensures of push => V009
        (
            "M02",
            ringbuf.replace(
                "        ensures self.count == old(self.count) + 1\n        ensures self.at(self.count - 1) == v",
                "        ensures self.at(self.count - 1) == v\n        ensures self.count == old(self.count) + 1",
            ),
            "V009",
        ),
        // M03: 9a pop head update -> self.head = self.slot(1); => V001
        (
            "M03",
            ringbuf.replace(
                "self.head = if self.head + 1 == N { 0 } else { self.head + 1 };",
                "self.head = self.slot(1);",
            ),
            "V001",
        ),
        // M04: 9a insert self.head = 0; before fail .Full; => V003
        (
            "M04",
            ringbuf.replace(
                "            fail .Full;",
                "            self.head = 0;\n            fail .Full;",
            ),
            "V003",
        ),
        // M05: 9a push: fail .Full; -> fail .Empty; => V003
        (
            "M05",
            ringbuf.replace("fail .Full;", "fail .Empty;"),
            "V003",
        ),
        // M06: 9a test RingBuf[u32, 4] -> RingBuf[u32, 0] => C010
        (
            "M06",
            ringbuf.replace("RingBuf[u32, 4]", "RingBuf[u32, 0]"),
            "C010",
        ),
        // M07: 9c @wrap_add(acc, src[i]) -> acc +% src[i] => L010
        (
            "M07",
            parser.replace("@wrap_add(acc, src[i])", "acc +% src[i]"),
            "L010",
        ),
        // M08: 9b delete l.accounts[dst].balance += amount; => V002
        (
            "M08",
            ledger.replace("    l.accounts[dst].balance += amount;\n", ""),
            "V002",
        ),
        // M09: 9b move apply(...); above the journal if => V003
        (
            "M09",
            ledger.replace(
                "    if !journal.append(src, dst, amount, clock.now()) {\n        fail .JournalFull;\n    }\n    apply(inout l, src, dst, amount);",
                "    apply(inout l, src, dst, amount);\n    if !journal.append(src, dst, amount, clock.now()) {\n        fail .JournalFull;\n    }",
            ),
            "V003",
        ),
        // M10: 9b ExecErr drops ..TransferErr => T080
        (
            "M10",
            ledger.replace(
                "pub enum ExecErr { ..TransferErr, JournalFull }",
                "pub enum ExecErr { JournalFull }",
            ),
            "T080",
        ),
        // M11: 9b take g: Grant -> g: Grant => K031
        (
            "M11",
            ledger.replace("take g: Grant", "g: Grant"),
            "K031",
        ),
        // M12: 9b delete try validate(...); in execute => V001
        (
            "M12",
            ledger.replace(
                "    let Grant { src, dst, amount } = g;\n    try validate(l, src, dst, amount);\n",
                "    let Grant { src, dst, amount } = g;\n",
            ),
            "V001",
        ),
        // M13: 9b replace accounts[0].balance = seed; with accounts[0].balance = 0; => V002
        (
            "M13",
            ledger.replace("accounts[0].balance = seed;", "accounts[0].balance = 0;"),
            "V002",
        ),
        // M14: 9c replace out.items[out.count] = f; with out.items[out.count + FRAMES_MAX] = f; => V005
        (
            "M14",
            parser.replace("out.items[out.count] = f;", "out.items[out.count + FRAMES_MAX] = f;"),
            "V005",
        ),
        // M15: 9c delete both ensures err of parse_all => V003
        (
            "M15",
            parser.replace(
                "    ensures err out.count <= FRAMES_MAX\n    ensures err forall(k in 0..out.count: out.items[k].body.hi <= src.len)\n",
                "",
            ),
            "V003",
        ),
        // M16: 9c at = f.next; -> at = at; => V007
        (
            "M16",
            parser.replace("at = f.next;", "at = at;"),
            "V007",
        ),
        // M17: 9c @wrap_add(acc, src[i]) -> acc + src[i] => V004
        (
            "M17",
            parser.replace("@wrap_add(acc, src[i])", "acc + src[i]"),
            "V004",
        ),
        // M18: 9c be16: << 8 -> << 7 => V010
        (
            "M18",
            parser.replace("<< 8", "<< 7"),
            "V010",
        ),
        // M19: 9c delete second requires of payload_bytes => V005
        (
            "M19",
            parser.replace("    requires frames.items[k].body.hi <= src.len\n", ""),
            "V005",
        ),
        // M20: 9c forall(k in ...) -> forall k in ... => P001
        (
            "M20",
            parser.replace(
                "forall(k in 0..out.count: out.items[k].body.hi <= src.len)",
                "forall k in 0..out.count: out.items[k].body.hi <= src.len",
            ),
            "P001",
        ),
        // M21: 9c drop ; after fail .TooMany => P001
        (
            "M21",
            parser.replace("fail .TooMany;", "fail .TooMany"),
            "P001",
        ),
        // M22: 9c decreases src.len - at -> decreases @count(...) => G005
        (
            "M22",
            parser.replace(
                "decreases src.len - at",
                "decreases @count(j in at..src.len: true)",
            ),
            "G005",
        ),
        // M23: 9c add impl Span { pub fn hi_mut(inout self) -> inout usize from self { self.hi } } => O003
        (
            "M23",
            format!(
                "{parser}\nimpl Span {{\n    pub fn hi_mut(inout self) -> inout usize from self {{\n        self.hi\n    }}\n}}\n"
            ),
            "O003",
        ),
    ];

    assert_eq!(mutants.len(), 23);
    for (id, mutated, expected) in mutants {
        let diags = full_pipeline(&mutated);
        let got = diags.first().map(|d| d.code.as_str());
        assert_eq!(
            got,
            Some(expected),
            "mutant {id}: expected FIRST diagnostic {expected}, got {got:?} (all: {diags:#?})"
        );
    }
}

#[test]
fn conformance_gate_executes_showcases_on_checked_mir_interpreter() {
    let root = repo_root();
    let load = |rel: &str| fs::read_to_string(root.join(rel)).unwrap();

    // 1. Run `@test fn ring_fifo()` inside `examples/ringbuf/ringbuf.bl`!
    let ring_src = load("examples/ringbuf/ringbuf.bl");
    let mut diags = DiagBag::new();
    let f = parse_file(&ring_src, FileId(0), ParseOptions::default()).unwrap();
    let pkg = resolve_package("ringbuf", vec![(FileId(0), f)], false, &mut diags);
    assert!(diags.is_empty(), "{diags:#?}");
    let mut interp = Interpreter::new(&pkg);
    interp
        .run_test("ring_fifo")
        .expect("ring_fifo @test must pass on checked MIR");

    // 2. Run a real transfer on `examples/ledger/ledger.bl` (genesis + apply)!
    let ledger_src = format!(
        "{}\n@test\nfn ledger_transfer_smoke() {{\n    var l = genesis(1000);\n    assert l.accounts[0].balance == 1000;\n    assert l.accounts[1].balance == 0;\n    apply(inout l, 0, 1, 250);\n    assert l.accounts[0].balance == 750;\n    assert l.accounts[1].balance == 250;\n}}\n",
        load("examples/ledger/ledger.bl")
    );
    let mut diags = DiagBag::new();
    let f = parse_file(&ledger_src, FileId(0), ParseOptions::default()).unwrap();
    let pkg = resolve_package("ledger", vec![(FileId(0), f)], false, &mut diags);
    assert!(diags.is_empty(), "{diags:#?}");
    let mut interp = Interpreter::new(&pkg);
    interp
        .run_test("ledger_transfer_smoke")
        .expect("ledger_transfer_smoke must pass on checked MIR");

    // 3. Run real binary wire frame parsing on `examples/frame_parser/frame_parser.bl`!
    // Frame format: [kind=7, len_hi=0, len_lo=3, sum=60, body=10, 20, 30]!
    let parser_src = format!(
        "{}\n@test\nfn frame_parse_smoke() {{\n    let wire: [u8; 7] = [7, 0, 3, 60, 10, 20, 30];\n    var out = frames_new();\n    parse_all(wire, inout out).expect(\"valid wire\");\n    assert out.count == 1;\n    assert out.items[0].kind == 7;\n    let p = payload_bytes(out, wire, 0);\n    assert p.len == 3;\n    assert p[0] == 10 && p[1] == 20 && p[2] == 30;\n}}\n",
        load("examples/frame_parser/frame_parser.bl")
    );
    let mut diags = DiagBag::new();
    let f = parse_file(&parser_src, FileId(0), ParseOptions::default()).unwrap();
    let pkg = resolve_package("frame_parser", vec![(FileId(0), f)], false, &mut diags);
    assert!(diags.is_empty(), "{diags:#?}");
    let mut interp = Interpreter::new(&pkg);
    interp
        .run_test("frame_parse_smoke")
        .expect("frame_parse_smoke must pass on checked MIR");
}
