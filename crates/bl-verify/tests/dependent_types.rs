use bl_diag::{DiagBag, FileId};
use bl_fmt::format_source;
use bl_hir::{resolve_package, Ty};
use bl_mir::{lower_package, Interpreter};
use bl_parser::{parse_file, ParseOptions};
use bl_typeck::check_package;
use bl_verify::verify_program;

fn compile_and_verify(src: &str) -> (Vec<String>, usize, usize) {
    let mut diags = DiagBag::new();
    let file = parse_file(src, FileId(0), ParseOptions::default())
        .unwrap_or_else(|e| panic!("parse failed: {:?}", e));
    let pkg = resolve_package("dep_test", vec![(FileId(0), file)], false, &mut diags);
    let _summary = check_package(&pkg, &mut diags);
    if !diags.is_empty() {
        let codes = diags.into_vec().into_iter().map(|d| d.code.to_string()).collect();
        return (codes, 0, 0);
    }
    let mir = lower_package(&pkg);
    let report = verify_program(&mir, &mut diags);
    let codes = diags.into_vec().into_iter().map(|d| d.code.to_string()).collect();
    (codes, report.failed_vcs, report.unproved_vcs)
}

#[test]
fn fin_indexed_type_family_proves_bounds_without_requires_and_rejects_oob_v012() {
    let valid_src = r#"
type Fin[ghost n: usize] = usize where self < n;

pub fn get(xs: [u64], i: Fin[xs.len]) -> (r: u64 where r == xs[i]) {
    xs[i]
}

pub fn first(xs: [u64] where xs.len > 0) -> (r: u64 where r == xs[0]) {
    get(xs, 0)
}

pub fn widen[ghost n: usize](i: Fin[n]) -> Fin[n + 1]
    requires n < 1000
{
    i + 1
}

@test fn fin_exec() {
    let arr: [u64; 3] = [10, 20, 30];
    let s: [u64] = arr[0..3];
    assert(get(s, 2) == 30);
    assert(first(s) == 10);
}
"#;

    // 1. Canonical formatter round-trips dependent syntax idempotently.
    let res1 = format_source(valid_src, FileId(0), ParseOptions::default()).expect("fmt1");
    assert!(res1.diagnostics.is_empty(), "unexpected fmt diags: {:?}", res1.diagnostics);
    let res2 = format_source(&res1.formatted, FileId(0), ParseOptions::default()).expect("fmt2");
    assert!(res2.diagnostics.is_empty());
    assert_eq!(res1.formatted, res2.formatted, "formatter must be idempotent on dependent syntax");

    // 2. Full Tier-0 + Tier-1 verification passes with zero failed/unproved VCs!
    let (codes, failed, unproved) = compile_and_verify(valid_src);
    assert!(
        codes.is_empty() && failed == 0 && unproved == 0,
        "expected clean verification for Fin[n], got codes={codes:?} failed={failed} unproved={unproved}"
    );

    // 3. Checked MIR interpreter executes the dependent program cleanly!
    let mut diags = DiagBag::new();
    let file = parse_file(valid_src, FileId(0), ParseOptions::default()).unwrap();
    let pkg = resolve_package("dep_test", vec![(FileId(0), file)], false, &mut diags);
    let mut interp = Interpreter::new(&pkg);
    interp.run_test("fin_exec").expect("fin_exec should pass");

    // 4. Out-of-bounds Fin[xs.len] call is rejected with V012!
    let bad_call = r#"
type Fin[ghost n: usize] = usize where self < n;

pub fn get(xs: [u64], i: Fin[xs.len]) -> u64 {
    xs[i]
}

pub fn bad(xs: [u64]) -> u64 {
    get(xs, xs.len)
}
"#;
    let (codes, failed, _) = compile_and_verify(bad_call);
    assert!(
        failed > 0 && codes.iter().any(|c| c == "V012"),
        "expected V012 on OOB Fin[xs.len] call, got codes={codes:?} failed={failed}"
    );

    // 5. Invalid return value for Fin[n] is rejected with V012!
    let bad_ret = r#"
type Fin[ghost n: usize] = usize where self < n;

pub fn bad_ret(n: usize where n > 0) -> Fin[n] {
    n
}
"#;
    let (codes, failed, _) = compile_and_verify(bad_ret);
    assert!(
        failed > 0 && codes.iter().any(|c| c == "V012"),
        "expected V012 on invalid Fin[n] return, got codes={codes:?} failed={failed}"
    );
}

#[test]
fn pi_types_dependent_params_and_return_binders_verify_and_reject_violations() {
    let valid_pi = r#"
pub fn clamp(x: usize, lo: usize, hi: usize where lo <= hi) -> (r: usize where lo <= r && r <= hi) {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

pub fn safe_lookup(xs: [u64] where xs.len > 0, raw: usize) -> u64 {
    let idx: usize = clamp(raw, 0, xs.len - 1);
    xs[idx]
}
"#;
    let (codes, failed, unproved) = compile_and_verify(valid_pi);
    assert!(
        codes.is_empty() && failed == 0 && unproved == 0,
        "expected clean Pi-type verification, got codes={codes:?} failed={failed} unproved={unproved}"
    );

    // Caller violates parameter `where lo <= hi` -> V012!
    let bad_caller = r#"
pub fn clamp(x: usize, lo: usize, hi: usize where lo <= hi) -> (r: usize where lo <= r && r <= hi) {
    if x < lo { lo } else if x > hi { hi } else { x }
}

pub fn inverted(x: usize) -> usize {
    clamp(x, 10, 5)
}
"#;
    let (codes, failed, _) = compile_and_verify(bad_caller);
    assert!(
        failed > 0 && codes.iter().any(|c| c == "V012"),
        "expected V012 on violated parameter where clause, got codes={codes:?}"
    );

    // Callee violates return `where` binder predicate -> V012!
    let bad_callee = r#"
pub fn bad_inc(x: usize where x < 100) -> (r: usize where r == x + 1) {
    x + 2
}
"#;
    let (codes, failed, _) = compile_and_verify(bad_callee);
    assert!(
        failed > 0 && codes.iter().any(|c| c == "V012"),
        "expected V012 on violated return where clause, got codes={codes:?}"
    );
}

#[test]
fn sigma_types_dependent_struct_fields_and_indexed_views_verify_and_erase_ghost_indices() {
    let valid_sigma = r#"
type Fin[ghost n: usize] = usize where self < n;

pub struct Range {
    pub lo: usize,
    pub hi: usize where lo <= hi,
}

pub struct BoundedIdx {
    pub len: usize,
    pub idx: Fin[len],
}

pub view struct SliceOf[T, ghost n: usize] {
    pub data: [T],
    invariant self.data.len == n;
}

pub fn make_range(a: usize, b: usize where a <= b) -> Range {
    Range { lo: a, hi: b }
}

pub fn range_span(r: Range) -> usize {
    r.hi - r.lo
}

pub fn make_bounded(xs: [u64] where xs.len > 0) -> BoundedIdx {
    BoundedIdx { len: xs.len, idx: 0 }
}

pub fn read_bounded(xs: [u64], b: BoundedIdx where b.len == xs.len) -> u64 {
    xs[b.idx]
}

pub fn wrap_slice(xs: [u64]) -> SliceOf[u64, xs.len] from xs {
    SliceOf[u64, xs.len] { data: xs }
}
"#;
    let (codes, failed, unproved) = compile_and_verify(valid_sigma);
    assert!(
        codes.is_empty() && failed == 0 && unproved == 0,
        "expected clean Sigma-type & SliceOf verification, got codes={codes:?} failed={failed} unproved={unproved}"
    );

    // Verify QTT-0 zero-runtime-overhead layout erasure for `SliceOf[u64, n]`!
    let mut diags = DiagBag::new();
    let file = parse_file(valid_sigma, FileId(0), ParseOptions::default()).unwrap();
    let pkg = resolve_package("dep_test", vec![(FileId(0), file)], false, &mut diags);
    let wrap_fn = pkg.lookup_fn("wrap_slice").unwrap();
    let slice_layout = pkg.layout_of(&Ty::Slice(Box::new(Ty::U64))).unwrap();
    let indexed_layout = pkg.layout_of(&wrap_fn.ret.ty).unwrap();
    assert_eq!(
        indexed_layout, slice_layout,
        "QTT-0 ghost index parameter must add zero bytes to struct layout"
    );

    // Invalid Sigma-type construction (`lo > hi`) -> V012!
    let bad_range = r#"
pub struct Range {
    pub lo: usize,
    pub hi: usize where lo <= hi,
}

pub fn bad() -> Range {
    Range { lo: 10, hi: 3 }
}
"#;
    let (codes, failed, _) = compile_and_verify(bad_range);
    assert!(
        failed > 0 && codes.iter().any(|c| c == "V012"),
        "expected V012 on invalid Sigma-type Range, got codes={codes:?}"
    );

    // Invalid BoundedIdx construction (`idx == len`) -> V012!
    let bad_bounded = r#"
type Fin[ghost n: usize] = usize where self < n;

pub struct BoundedIdx {
    pub len: usize,
    pub idx: Fin[len],
}

pub fn bad() -> BoundedIdx {
    BoundedIdx { len: 4, idx: 4 }
}
"#;
    let (codes, failed, _) = compile_and_verify(bad_bounded);
    assert!(
        failed > 0 && codes.iter().any(|c| c == "V012"),
        "expected V012 on invalid BoundedIdx Fin[len], got codes={codes:?}"
    );
}

#[test]
fn tier0_rejects_ghost_erasure_t063_forward_telescope_t061_float_t090_and_div_t060() {
    // T063: reading QTT-0 erased `ghost` index parameter in runtime code!
    let leak_ghost = r#"
pub fn leak[ghost n: usize]() -> usize {
    n
}
"#;
    let (codes, _, _) = compile_and_verify(leak_ghost);
    assert!(
        codes.iter().any(|c| c == "T063"),
        "expected T063 when reading erased ghost index in runtime code, got {codes:?}"
    );

    // T061: forward reference in Π-type parameter telescope!
    let fwd_param = r#"
pub fn bad_order(a: usize where a < b, b: usize) -> usize {
    a
}
"#;
    let (codes, _, _) = compile_and_verify(fwd_param);
    assert!(
        codes.iter().any(|c| c == "T061"),
        "expected T061 on forward parameter reference, got {codes:?}"
    );

    // T061: forward reference in Σ-type field telescope!
    let fwd_field = r#"
pub struct BadOrder {
    pub a: usize where a < b,
    pub b: usize,
}
"#;
    let (codes, _, _) = compile_and_verify(fwd_field);
    assert!(
        codes.iter().any(|c| c == "T061"),
        "expected T061 on forward field reference, got {codes:?}"
    );

    // T090: float in ghost index parameter!
    let float_ghost = r#"
type Bad[ghost x: f64] = usize where self > 0;
"#;
    let (codes, _, _) = compile_and_verify(float_ghost);
    assert!(
        codes.iter().any(|c| c == "T090"),
        "expected T090 on float ghost index param, got {codes:?}"
    );

    // T060: unguarded division in parameter where clause!
    let unguarded_div = r#"
pub fn bad_div(d: usize where 10 / d > 0) -> usize {
    d
}
"#;
    let (codes, _, _) = compile_and_verify(unguarded_div);
    assert!(
        codes.iter().any(|c| c == "T060"),
        "expected T060 on unguarded division in parameter where clause, got {codes:?}"
    );
}
