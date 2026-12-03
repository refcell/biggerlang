pub mod bigint;
pub mod simplex;
pub mod smt;

use bl_ast::*;
use bl_diag::{CexVal, DiagBag, Diagnostic, FixHint, Span};
use bl_hir::*;
use bl_mir::{CheckKind, MirCert, MirProgram};
use smt::{filter_user_model, prove, Formula, ProofResult, Term};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub total_vcs: usize,
    pub proved_vcs: usize,
    pub failed_vcs: usize,
    pub unproved_vcs: usize,
    pub cert: MirCert,
}

/// Run BiggerLang's native formal verifier (`bl verify`) over every executable function & lemma.
/// Generates VCs for V001–V012, proves them in our native DPLL(T)+Simplex+Array+Reducer solver,
/// certifies proven `CheckId`s into `MirCert`, and reports counterexamples in deterministic source order.
pub fn verify_program(mir: &MirProgram, diags: &mut DiagBag) -> VerifyReport {
    let mut cert = MirCert::default();
    let mut failed_vcs = 0usize;
    let mut unproved_vcs = 0usize;

    for func in &mir.pkg.funcs {
        if func.kind == FnKind::Ghost || func.is_trusted || func.body.is_none() {
            continue;
        }
        let mut vc = FnVerifier::new(&mir.pkg, mir, func, &mut cert, diags);
        vc.verify();
        failed_vcs += vc.failed;
        unproved_vcs += vc.unproved;
        if vc.failed == 0 && vc.unproved == 0 {
            cert.certified_fns.insert(func.key.clone());
        }
    }

    diags.sort_deterministic();
    VerifyReport {
        total_vcs: cert.total_vcs,
        proved_vcs: cert.proved_vcs,
        failed_vcs,
        unproved_vcs,
        cert,
    }
}

/// Symbolic representation of a program value during symbolic execution.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SymVal {
    Scalar(Term),
    /// Struct fields (recursively supports nested structs and array-of-struct field projections!).
    Struct {
        ty_name: String,
        fields: BTreeMap<String, SymVal>,
    },
    /// Array or slice of scalars or structs (projected per field for disjoint-field frame axioms!).
    Seq {
        len: Term,
        elem_ty: Ty,
        /// For scalar elements: single array term.
        scalar_arr: Option<Term>,
        /// For struct elements (including nested structs): map of dotted field path -> array term!
        field_arrs: BTreeMap<String, Term>,
    },
    /// Tagged enum or error/option value.
    EnumTag(Term),
}

impl SymVal {
    fn as_scalar(&self) -> Option<&Term> {
        match self {
            SymVal::Scalar(t) | SymVal::EnumTag(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
struct SymState {
    env: BTreeMap<String, SymVal>,
    old_env: BTreeMap<String, SymVal>,
    types: BTreeMap<String, Ty>,
    assumptions: Vec<Formula>,
    fresh_counter: u32,
}

impl SymState {
    fn fresh_var(&mut self, prefix: &str) -> Term {
        self.fresh_counter += 1;
        Term::var(format!("__{prefix}_{}", self.fresh_counter))
    }

    fn fresh_named(&mut self, name: impl Into<String>) -> Term {
        Term::var(name.into())
    }
}

struct FnVerifier<'a> {
    pkg: &'a Package,
    mir: &'a MirProgram,
    func: &'a FnInfo,
    cert: &'a mut MirCert,
    diags: &'a mut DiagBag,
    enum_tags: BTreeMap<String, i128>,
    failed: usize,
    unproved: usize,
}

impl<'a> FnVerifier<'a> {
    fn new(
        pkg: &'a Package,
        mir: &'a MirProgram,
        func: &'a FnInfo,
        cert: &'a mut MirCert,
        diags: &'a mut DiagBag,
    ) -> Self {
        let mut enum_tags = BTreeMap::new();
        let mut next_tag = 1i128;
        for e in pkg.enums.values() {
            for v in &e.variants {
                enum_tags.entry(v.name.clone()).or_insert_with(|| {
                    let t = next_tag;
                    next_tag += 1;
                    t
                });
            }
        }
        Self {
            pkg,
            mir,
            func,
            cert,
            diags,
            enum_tags,
            failed: 0,
            unproved: 0,
        }
    }

    fn tag_of(&self, variant: &str) -> i128 {
        self.enum_tags.get(variant).copied().unwrap_or(0)
    }

    fn verify(&mut self) {
        let mut st = SymState {
            env: BTreeMap::new(),
            old_env: BTreeMap::new(),
            types: BTreeMap::new(),
            assumptions: Vec::new(),
            fresh_counter: 0,
        };

        // 1. Bind top-level constants.
        for (name, c) in &self.pkg.consts {
            if let ConstVal::Int(n) = c.val {
                st.env.insert(name.clone(), SymVal::Scalar(Term::c(n)));
                st.types.insert(name.clone(), c.ty.clone());
            }
        }

        // 2. Bind const generic parameters (with refinement predicates like `Cap: self > 0 && self <= 1_048_576`).
        for tp in self
            .func
            .owner_tparams
            .iter()
            .chain(self.func.tparams.iter())
        {
            if tp.is_const || tp.is_ghost_index {
                let cty = tp.const_ty.clone().unwrap_or(Ty::Usize);
                let term = Term::var(tp.name.clone());
                self.assume_type_bounds(&term, &cty, &mut st.assumptions);
                st.env.insert(tp.name.clone(), SymVal::Scalar(term));
                st.types.insert(tp.name.clone(), cty);
            }
        }

        // 3. Bind function parameters (with integer bounds + struct invariants).
        for p in &self.func.params {
            let sv = self.fresh_sym_for_ty(&p.name, &p.ty, &mut st);
            self.assume_dependent_ty(&sv, &p.ty, p.ty_ast.as_ref(), &mut st);
            st.env.insert(p.name.clone(), sv);
            st.types.insert(p.name.clone(), p.ty.clone());
            if let Some(w) = &p.where_clause {
                let f = self.eval_spec_formula(w, &mut st, None, None, false);
                st.assumptions.push(f);
            }
        }

        // Snapshot `old(...)` state BEFORE body execution!
        st.old_env = st.env.clone();

        // 4. Check contract well-formedness left-to-right (V009 — catches M02!).
        self.check_contract_well_formedness(&st);

        // 5. Assume `requires` clauses.
        for c in &self.func.clauses {
            if c.kind == ClauseKind::Requires {
                let f = self.eval_spec_formula(&c.expr, &mut st, None, None, false);
                st.assumptions.push(f);
            }
        }

        // 6. Symbolically execute function body, checking V001/V003/V004/V005/V006/V007/V008/V010/V011!
        let body = self.func.body.as_ref().unwrap().clone();
        let exit_span = Span::new(body.span.file, body.span.end.saturating_sub(1), body.span.end);
        let outcome = self.exec_block(&body, &mut st);

        // 7. If normal exit is reachable, verify struct invariants (V008) & `ensures` postconditions (V002)!
        if let ExecFlow::Normal(ret_val) = outcome {
            self.check_normal_exit(&st, ret_val.as_ref(), exit_span);
        }
    }

    /// Left-to-right contract well-formedness check (§6.2, V009 — catches M02!).
    /// In `ensures` clause `i`, every pure call `self.at(arg)` must satisfy `at`'s `requires`
    /// and arithmetic definedness using ONLY parameter bounds, `requires`, and earlier `ensures` `0..i`!
    fn check_contract_well_formedness(&mut self, entry_st: &SymState) {
        let mut wf_st = entry_st.clone();
        // Create fresh post-state symbols for `inout` parameters & `result`.
        for p in &self.func.params {
            if p.mode == Mode::Inout {
                let post_sv = self.fresh_sym_for_ty(&format!("{}_post", p.name), &p.ty, &mut wf_st);
                wf_st.env.insert(p.name.clone(), post_sv);
            }
        }
        let ret_ok_ty = match &self.func.ret.ty {
            Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
            other => other.clone(),
        };
        let res_sv = self.fresh_sym_for_ty("result", &ret_ok_ty, &mut wf_st);
        wf_st.env.insert("result".into(), res_sv);

        for c in &self.func.clauses {
            if c.kind == ClauseKind::Requires {
                self.check_spec_expr_wf(&c.expr, &mut wf_st, c.span);
                let f = self.eval_spec_formula(&c.expr, &mut wf_st, None, None, false);
                wf_st.assumptions.push(f);
            }
        }
        for c in &self.func.clauses {
            if c.kind == ClauseKind::Ensures {
                self.check_spec_expr_wf(&c.expr, &mut wf_st, c.span);
                let f = self.eval_spec_formula(&c.expr, &mut wf_st, None, None, false);
                wf_st.assumptions.push(f);
            }
        }
    }

    fn check_spec_expr_wf(&mut self, expr: &Expr, st: &mut SymState, clause_span: Span) {
        match &expr.kind {
            ExprKind::Paren(e) | ExprKind::Unary { expr: e, .. } => {
                self.check_spec_expr_wf(e, st, clause_span);
            }
            ExprKind::Binary { op, left, right } => {
                self.check_spec_expr_wf(left, st, clause_span);
                if *op == BinOp::And || *op == BinOp::Imply {
                    let mut rhs_st = st.clone();
                    let lf = self.eval_spec_formula(left, &mut rhs_st, None, None, false);
                    rhs_st.assumptions.push(lf);
                    self.check_spec_expr_wf(right, &mut rhs_st, clause_span);
                } else {
                    self.check_spec_expr_wf(right, st, clause_span);
                }
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(id) = &callee.kind {
                    if id.name == "old" {
                        return;
                    }
                }
                for a in args {
                    self.check_spec_expr_wf(&a.expr, st, clause_span);
                }
                // If calling a method with `requires` (e.g. `self.at(self.count - 1)`), verify those `requires`
                // AND unsigned non-underflow of arguments!
                if let ExprKind::Field { base, field } = &callee.kind {
                    if let Some(ty_name) = self.expr_struct_name(base, st) {
                        if let Some(m) = self.pkg.lookup_method(&ty_name, &field.name).cloned() {
                            let recv_sv = self.eval_sym_val(base, st);
                            let mut call_st = st.clone();
                            call_st.env.insert("self".into(), recv_sv);
                            for (p, a) in m.params.iter().skip(1).zip(args.iter()) {
                                let av = self.eval_spec_term(&a.expr, st, None, None, false);
                                // Check unsigned underflow for `u32`/`u64`/`usize` arguments in spec call!
                                if p.ty.is_unsigned() {
                                    self.check_vc(
                                        "V009",
                                        None,
                                        a.span,
                                        &st.assumptions,
                                        &Formula::ge(av.clone(), Term::c(0)),
                                        format!(
                                            "contract well-formedness: '{}' argument '{}' may underflow '{}'",
                                            m.key,
                                            p.name,
                                            p.ty.display()
                                        ),
                                        Some("order 'ensures' clauses so bounds are established before calling this function"),
                                    );
                                }
                                call_st.env.insert(p.name.clone(), SymVal::Scalar(av));
                            }
                            for req in m.clauses.iter().filter(|cl| cl.kind == ClauseKind::Requires) {
                                let goal = self.eval_spec_formula(&req.expr, &mut call_st, None, None, false);
                                self.check_vc(
                                    "V009",
                                    None,
                                    expr.span,
                                    &st.assumptions,
                                    &goal,
                                    format!(
                                        "contract well-formedness: '{}' precondition not established by prior clauses",
                                        m.key
                                    ),
                                    Some("place the clause establishing this precondition earlier in the contract"),
                                );
                            }
                        }
                    }
                }
            }
            ExprKind::Quant { var, range, body, .. } => {
                let lo = self.eval_spec_term(&range.lo, st, None, None, false);
                let hi = self.eval_spec_term(&range.hi, st, None, None, false);
                let mut qst = st.clone();
                let kv = Term::var(format!("__wf_{}", var.name));
                qst.env.insert(var.name.clone(), SymVal::Scalar(kv.clone()));
                qst.assumptions.push(Formula::le(lo, kv.clone()));
                qst.assumptions.push(Formula::lt(kv, hi));
                self.check_spec_expr_wf(body, &mut qst, clause_span);
            }
            _ => {}
        }
    }

    fn fresh_sym_for_ty(&self, prefix: &str, ty: &Ty, st: &mut SymState) -> SymVal {
        match ty {
            Ty::Struct { name, targs, .. } => {
                let mut fields = BTreeMap::new();
                if let Some(s) = self.pkg.structs.get(name) {
                    let (tm, cm) = build_subst_maps(&s.tparams, targs);
                    for f in &s.fields {
                        let fty = f.ty.subst(&tm, &cm);
                        let fv = self.fresh_sym_for_ty(&format!("{prefix}.{}", f.name), &fty, st);
                        fields.insert(f.name.clone(), fv);
                    }
                }
                let sv = SymVal::Struct {
                    ty_name: name.clone(),
                    fields,
                };
                // Inject struct invariants!
                self.assume_struct_invariant(name, &sv, st);
                sv
            }
            Ty::Array { elem, len } => {
                let len_term = self.const_to_term(len, st);
                self.make_fresh_seq(prefix, elem, len_term, st)
            }
            Ty::Slice(elem) => {
                let len_term = st.fresh_named(format!("{prefix}.len"));
                st.assumptions.push(Formula::ge(len_term.clone(), Term::c(0)));
                st.assumptions
                    .push(Formula::le(len_term.clone(), Term::c(u64::MAX as i128)));
                self.make_fresh_seq(prefix, elem, len_term, st)
            }
            Ty::Str => {
                let len_term = st.fresh_named(format!("{prefix}.len"));
                st.assumptions.push(Formula::ge(len_term.clone(), Term::c(0)));
                st.assumptions
                    .push(Formula::le(len_term.clone(), Term::c(u64::MAX as i128)));
                self.make_fresh_seq(prefix, &Ty::U8, len_term, st)
            }
            Ty::Enum { .. } => {
                let t = st.fresh_named(prefix);
                SymVal::EnumTag(t)
            }
            _ => {
                let t = st.fresh_named(prefix);
                self.assume_type_bounds(&t, ty, &mut st.assumptions);
                SymVal::Scalar(t)
            }
        }
    }

    fn make_fresh_seq(
        &self,
        prefix: &str,
        elem_ty: &Ty,
        len_term: Term,
        st: &mut SymState,
    ) -> SymVal {
        let mut field_arrs = BTreeMap::new();
        self.collect_struct_field_paths(elem_ty, "", &mut |path, _leaf_ty| {
            field_arrs.insert(path.clone(), st.fresh_named(format!("{prefix}.{path}")));
        });
        if field_arrs.is_empty() {
            SymVal::Seq {
                len: len_term,
                elem_ty: elem_ty.clone(),
                scalar_arr: Some(st.fresh_named(prefix)),
                field_arrs,
            }
        } else {
            SymVal::Seq {
                len: len_term,
                elem_ty: elem_ty.clone(),
                scalar_arr: None,
                field_arrs,
            }
        }
    }

    fn collect_struct_field_paths(&self, ty: &Ty, prefix: &str, cb: &mut impl FnMut(String, &Ty)) {
        if let Ty::Struct { name, targs, .. } = ty {
            if let Some(s) = self.pkg.structs.get(name) {
                let (tm, cm) = build_subst_maps(&s.tparams, targs);
                for f in &s.fields {
                    let fty = f.ty.subst(&tm, &cm);
                    let path = if prefix.is_empty() {
                        f.name.clone()
                    } else {
                        format!("{prefix}.{}", f.name)
                    };
                    if matches!(fty, Ty::Struct { .. }) {
                        self.collect_struct_field_paths(&fty, &path, cb);
                    } else {
                        cb(path, &fty);
                    }
                }
            }
        }
    }

    fn assume_type_bounds(&self, term: &Term, ty: &Ty, out: &mut Vec<Formula>) {
        if let Some((lo, hi)) = ty.int_bounds() {
            out.push(Formula::ge(term.clone(), Term::c(lo)));
            out.push(Formula::le(term.clone(), Term::c(hi)));
        }
        if let Ty::Refinement { name, .. } = ty {
            if let Some(tinfo) = self.pkg.types.get(name) {
                if let Some(pred) = &tinfo.refinement {
                    let mut tmp = SymState {
                        env: BTreeMap::new(),
                        old_env: BTreeMap::new(),
                        types: BTreeMap::new(),
                        assumptions: Vec::new(),
                        fresh_counter: 0,
                    };
                    tmp.env.insert("self".into(), SymVal::Scalar(term.clone()));
                    let f = self.eval_spec_formula(pred, &mut tmp, None, None, false);
                    out.push(f);
                }
            }
        }
    }

    /// R83: Assume dependent index / refinement / Σ-field predicates for `sv` of type `ty`.
    fn assume_dependent_ty(
        &self,
        sv: &SymVal,
        ty: &Ty,
        ty_ast: Option<&TypeExpr>,
        st: &mut SymState,
    ) {
        match ty {
            Ty::Refinement { name, targs, .. } => {
                if let Some(tinfo) = self.pkg.types.get(name) {
                    if let Some(pred) = &tinfo.refinement {
                        let mut sub = st.clone();
                        self.bind_dependent_tparams(&tinfo.tparams, targs, ty_ast, st, &mut sub);
                        sub.env.insert("self".into(), sv.clone());
                        let f = self.eval_spec_formula(pred, &mut sub, None, None, false);
                        st.assumptions.push(f);
                    }
                }
            }
            Ty::Struct { name, targs, .. } => {
                if let Some(s) = self.pkg.structs.get(name) {
                    let has_dep = s.tparams.iter().any(|tp| tp.is_ghost_index)
                        || s.fields.iter().any(|f| {
                            f.where_clause.is_some() || matches!(f.ty, Ty::Refinement { .. })
                        });
                    if !has_dep {
                        return;
                    }
                    let mut sub = st.clone();
                    self.bind_dependent_tparams(&s.tparams, targs, ty_ast, st, &mut sub);
                    sub.env.insert("self".into(), sv.clone());
                    let (tm, cm) = build_subst_maps(&s.tparams, targs);
                    if let SymVal::Struct { fields, .. } = sv {
                        for f in &s.fields {
                            if let Some(fv) = fields.get(&f.name) {
                                let fty = f.ty.subst(&tm, &cm);
                                self.assume_dependent_ty(fv, &fty, f.ty_ast.as_ref(), &mut sub);
                                sub.env.insert(f.name.clone(), fv.clone());
                                if let Some(w) = &f.where_clause {
                                    let wf = self.eval_spec_formula(w, &mut sub, None, None, false);
                                    sub.assumptions.push(wf);
                                }
                            }
                        }
                    }
                    for inv in &s.invariants {
                        let f = self.eval_spec_formula(inv, &mut sub, None, None, false);
                        sub.assumptions.push(f);
                    }
                    let base_len = st.assumptions.len();
                    for a in sub.assumptions.into_iter().skip(base_len) {
                        st.assumptions.push(a);
                    }
                }
            }
            _ => {}
        }
    }

    /// R83: Verify dependent type obligations (value-indexed refinements & Σ-types) with `V012`.
    #[allow(clippy::too_many_arguments)]
    fn check_dependent_ty(
        &mut self,
        sv: &SymVal,
        ty: &Ty,
        ty_ast: Option<&TypeExpr>,
        scope_st: &SymState,
        assumptions: &[Formula],
        span: Span,
        ctx: &str,
    ) {
        match ty {
            Ty::Refinement { name, targs, .. } => {
                if let Some(tinfo) = self.pkg.types.get(name).cloned() {
                    if let Some(pred) = &tinfo.refinement {
                        let mut sub = scope_st.clone();
                        self.bind_dependent_tparams(&tinfo.tparams, targs, ty_ast, scope_st, &mut sub);
                        sub.env.insert("self".into(), sv.clone());
                        let goal = self.eval_spec_formula(pred, &mut sub, None, None, false);
                        self.check_vc(
                            "V012",
                            None,
                            span,
                            assumptions,
                            &goal,
                            format!(
                                "dependent type '{}' predicate may not hold for {ctx}",
                                ty.display()
                            ),
                            None,
                        );
                    }
                }
            }
            Ty::Struct { name, targs, .. } => {
                if let Some(s) = self.pkg.structs.get(name).cloned() {
                    let has_dep = s.tparams.iter().any(|tp| tp.is_ghost_index)
                        || s.fields.iter().any(|f| {
                            f.where_clause.is_some() || matches!(f.ty, Ty::Refinement { .. })
                        });
                    if !has_dep {
                        return;
                    }
                    let mut sub = scope_st.clone();
                    self.bind_dependent_tparams(&s.tparams, targs, ty_ast, scope_st, &mut sub);
                    sub.env.insert("self".into(), sv.clone());
                    let (tm, cm) = build_subst_maps(&s.tparams, targs);
                    let mut local_assump = assumptions.to_vec();
                    if let SymVal::Struct { fields, .. } = sv {
                        for f in &s.fields {
                            if let Some(fv) = fields.get(&f.name) {
                                let fty = f.ty.subst(&tm, &cm);
                                self.check_dependent_ty(
                                    fv,
                                    &fty,
                                    f.ty_ast.as_ref(),
                                    &sub,
                                    &local_assump,
                                    span,
                                    &format!("{}.{}.{}", ctx, s.name, f.name),
                                );
                                sub.env.insert(f.name.clone(), fv.clone());
                                if let Some(w) = &f.where_clause {
                                    let goal = self.eval_spec_formula(w, &mut sub, None, None, false);
                                    self.check_vc(
                                        "V012",
                                        None,
                                        span,
                                        &local_assump,
                                        &goal,
                                        format!(
                                            "dependent field '{}.{}' where clause may not hold",
                                            s.name, f.name
                                        ),
                                        None,
                                    );
                                    local_assump.push(goal);
                                }
                            }
                        }
                    }
                    if s.tparams.iter().any(|tp| tp.is_ghost_index) {
                        for inv in &s.invariants {
                            let goal = self.eval_spec_formula(inv, &mut sub, None, None, false);
                            self.check_vc(
                                "V012",
                                None,
                                span,
                                &local_assump,
                                &goal,
                                format!(
                                    "indexed struct '{}' invariant may not hold for {ctx}",
                                    s.name
                                ),
                                None,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn bind_dependent_tparams(
        &self,
        tparams: &[ResolvedTParam],
        targs: &[TyArg],
        ty_ast: Option<&TypeExpr>,
        eval_st: &SymState,
        target_st: &mut SymState,
    ) {
        let ast_args: Option<&[TypeArg]> = ty_ast.and_then(|te| match te {
            TypeExpr::Nom(nom) => Some(nom.args.as_slice()),
            TypeExpr::ErrorUnion { ok, .. } => match ok.as_ref() {
                TypeExpr::Nom(nom) => Some(nom.args.as_slice()),
                _ => None,
            },
            _ => None,
        });
        for (idx, tp) in tparams.iter().enumerate() {
            if !(tp.is_const || tp.is_ghost_index) {
                continue;
            }
            let term = if let Some(arg) = ast_args.and_then(|a| a.get(idx)) {
                self.eval_type_arg_term(arg, eval_st)
            } else if let Some(TyArg::Const(c)) = targs.get(idx) {
                self.const_to_term(c, eval_st)
            } else {
                Term::var(tp.name.clone())
            };
            target_st.env.insert(tp.name.clone(), SymVal::Scalar(term));
        }
    }

    fn eval_type_arg_term(&self, arg: &TypeArg, st: &SymState) -> Term {
        match arg {
            TypeArg::IntLit(n, _, _) => Term::c(*n),
            TypeArg::CharLit(c, _, _) => Term::c(*c as i128),
            TypeArg::BoolLit(b, _) => Term::c(i128::from(*b)),
            TypeArg::ConstExpr(e) => {
                let mut tmp = st.clone();
                self.eval_spec_term(e, &mut tmp, None, None, false)
            }
            TypeArg::Type(TypeExpr::Nom(nom)) if nom.args.is_empty() => {
                let mut iter = nom.path.segments.iter();
                if let Some(first) = iter.next() {
                    let mut expr = Expr {
                        kind: ExprKind::Ident(first.clone()),
                        span: first.span,
                    };
                    for seg in iter {
                        let span = expr.span.merge(seg.span);
                        expr = Expr {
                            kind: ExprKind::Field {
                                base: Box::new(expr),
                                field: seg.clone(),
                            },
                            span,
                        };
                    }
                    let mut tmp = st.clone();
                    return self.eval_spec_term(&expr, &mut tmp, None, None, false);
                }
                Term::c(0)
            }
            _ => Term::c(0),
        }
    }

    fn assume_struct_invariant(&self, struct_name: &str, sv: &SymVal, st: &mut SymState) {
        let Some(s) = self.pkg.structs.get(struct_name) else {
            return;
        };
        if s.invariants.is_empty() {
            return;
        }
        let mut sub = st.clone();
        sub.env.insert("self".into(), sv.clone());
        for inv in &s.invariants {
            let f = self.eval_spec_formula(inv, &mut sub, None, None, false);
            st.assumptions.push(f);
        }
    }

    fn check_struct_invariant(
        &mut self,
        struct_name: &str,
        sv: &SymVal,
        st: &SymState,
        span: Span,
    ) {
        let Some(s) = self.pkg.structs.get(struct_name).cloned() else {
            return;
        };
        if s.invariants.is_empty() {
            return;
        }
        let mut sub = st.clone();
        sub.env.insert("self".into(), sv.clone());
        for inv in &s.invariants {
            let goal = self.eval_spec_formula(inv, &mut sub, None, None, false);
            self.check_vc(
                "V008",
                None,
                span,
                &st.assumptions,
                &goal,
                format!("struct '{}' invariant may not hold", struct_name),
                None,
            );
        }
    }

    fn const_to_term(&self, c: &ConstVal, st: &SymState) -> Term {
        match c {
            ConstVal::Int(n) => Term::c(*n),
            ConstVal::Param(p) => st
                .env
                .get(p)
                .and_then(|sv| sv.as_scalar().cloned())
                .unwrap_or_else(|| Term::var(p.clone())),
            ConstVal::Expr(e) => {
                let inner = e
                    .strip_prefix("usize(")
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(e);
                if let Some(sv) = st.env.get(inner) {
                    if let Some(t) = sv.as_scalar() {
                        return t.clone();
                    }
                }
                if let Some(ci) = self.pkg.consts.get(inner) {
                    if let ConstVal::Int(n) = ci.val {
                        return Term::c(n);
                    }
                }
                Term::var(inner.to_string())
            }
            ConstVal::Bool(b) => Term::c(i128::from(*b)),
        }
    }

    fn exec_block(&mut self, block: &Block, st: &mut SymState) -> ExecFlow {
        let mut last_val = None;
        for stmt in &block.stmts {
            match self.exec_stmt(stmt, st) {
                ExecFlow::Normal(v) => last_val = v,
                ExecFlow::Diverged => return ExecFlow::Diverged,
            }
        }
        if let Some(tail) = &block.tail {
            let v = self.exec_expr(tail, st);
            ExecFlow::Normal(Some(v))
        } else {
            ExecFlow::Normal(last_val)
        }
    }

    fn exec_stmt(&mut self, stmt: &Stmt, st: &mut SymState) -> ExecFlow {
        match stmt {
            Stmt::Let {
                is_ghost,
                pattern,
                ty,
                init,
                ..
            } => {
                if *is_ghost {
                    return ExecFlow::Normal(None);
                }
                let val = self.exec_expr(init, st);
                let val_ty = ty
                    .as_ref()
                    .map(|t| {
                        resolve_type_expr(
                            self.pkg,
                            t,
                            self.self_ty(),
                            &self.tparam_names(),
                            &mut DiagBag::new(),
                        )
                    })
                    .unwrap_or_else(|| self.infer_expr_ty(init, st));
                if let Some(t_ast) = ty {
                    let assump_snap = st.assumptions.clone();
                    self.check_dependent_ty(
                        &val,
                        &val_ty,
                        Some(t_ast),
                        st,
                        &assump_snap,
                        init.span,
                        "let binding",
                    );
                }
                let val_for_dep = val.clone();
                self.bind_sym_pattern(pattern, val, &val_ty, st);
                if let Some(t_ast) = ty {
                    self.assume_dependent_ty(&val_for_dep, &val_ty, Some(t_ast), st);
                }
                ExecFlow::Normal(None)
            }
            Stmt::Var {
                is_ghost,
                name,
                ty,
                init,
                ..
            } => {
                if *is_ghost {
                    return ExecFlow::Normal(None);
                }
                let val = self.exec_expr(init, st);
                let val_ty = ty
                    .as_ref()
                    .map(|t| {
                        resolve_type_expr(
                            self.pkg,
                            t,
                            self.self_ty(),
                            &self.tparam_names(),
                            &mut DiagBag::new(),
                        )
                    })
                    .unwrap_or_else(|| self.infer_expr_ty(init, st));
                st.env.insert(name.name.clone(), val);
                st.types.insert(name.name.clone(), val_ty);
                ExecFlow::Normal(None)
            }
            Stmt::Assign {
                target,
                op,
                value,
                span,
            } => {
                // Check target index bounds before mutating!
                self.check_place_bounds(target, st);
                let rhs = self.exec_expr(value, st);
                let target_ty = self.infer_expr_ty(target, st);
                let new_val = if *op == AssignOp::Assign {
                    rhs
                } else {
                    let cur = self.eval_sym_val(target, st);
                    let a = cur.as_scalar().cloned().unwrap_or(Term::c(0));
                    let b = rhs.as_scalar().cloned().unwrap_or(Term::c(0));
                    let res = match op {
                        AssignOp::AddAssign => Term::add(a, b),
                        AssignOp::SubAssign => Term::sub(a, b),
                        AssignOp::MulAssign => {
                            if let Term::Const(k) = b {
                                Term::mul_const(a, k)
                            } else if let Term::Const(k) = a {
                                Term::mul_const(b, k)
                            } else {
                                st.fresh_var("mul")
                            }
                        }
                        AssignOp::Assign => unreachable!(),
                        _ => st.fresh_var("assign"),
                    };
                    self.check_arith_bounds(&res, &target_ty, *span, st);
                    SymVal::Scalar(res)
                };
                self.assign_place(target, new_val, st, *span);
                ExecFlow::Normal(None)
            }
            Stmt::Expr { expr, .. } => {
                let _ = self.exec_expr(expr, st);
                ExecFlow::Normal(None)
            }
            Stmt::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let cond_f = self.exec_cond_formula(cond, st);
                let mut then_st = st.clone();
                then_st.assumptions.push(cond_f.clone());
                let then_flow = self.exec_block(then_block, &mut then_st);

                let mut else_st = st.clone();
                else_st.assumptions.push(Formula::not(cond_f.clone()));
                let else_flow = if let Some(eb) = else_branch {
                    match eb {
                        StmtElse::Block(b) => self.exec_block(b, &mut else_st),
                        StmtElse::If(s) => self.exec_stmt(s, &mut else_st),
                    }
                } else {
                    ExecFlow::Normal(None)
                };

                match (then_flow, else_flow) {
                    (ExecFlow::Diverged, ExecFlow::Diverged) => ExecFlow::Diverged,
                    (ExecFlow::Diverged, ExecFlow::Normal(v)) => {
                        *st = else_st;
                        ExecFlow::Normal(v)
                    }
                    (ExecFlow::Normal(v), ExecFlow::Diverged) => {
                        *st = then_st;
                        ExecFlow::Normal(v)
                    }
                    (ExecFlow::Normal(tv), ExecFlow::Normal(ev)) => {
                        self.merge_states(st, &cond_f, &then_st, &else_st);
                        let merged = match (tv, ev) {
                            (Some(a), Some(b)) => Some(Self::merge_sym_val(&cond_f, &a, &b)),
                            (Some(a), None) => Some(a),
                            (None, Some(b)) => Some(b),
                            (None, None) => None,
                        };
                        ExecFlow::Normal(merged)
                    }
                }
            }
            Stmt::While {
                cond,
                invariants,
                decreases,
                body,
                span,
                ..
            } => {
                // 1. Check loop invariants hold on entry (V006).
                for inv in invariants {
                    let g = self.eval_spec_formula(inv, st, None, None, false);
                    self.check_vc(
                        "V006",
                        None,
                        inv.span,
                        &st.assumptions,
                        &g,
                        "loop invariant may not hold on entry",
                        None,
                    );
                }

                // 2. Havoc variables modified by the loop body and assume invariants + guard!
                let modified = collect_modified_roots(body);
                for root in &modified {
                    if let Some(ty) = st.types.get(root).cloned() {
                        let fv = self.fresh_sym_for_ty(&format!("{root}_loop"), &ty, st);
                        st.env.insert(root.clone(), fv);
                    }
                }
                for inv in invariants {
                    let f = self.eval_spec_formula(inv, st, None, None, false);
                    st.assumptions.push(f);
                }

                // 3. Verify one arbitrary iteration preserves invariants & decreases measure!
                let mut iter_st = st.clone();
                let cond_f = self.exec_cond_formula(cond, &mut iter_st);
                iter_st.assumptions.push(cond_f.clone());

                let dec_before = decreases
                    .as_ref()
                    .map(|d| self.eval_spec_term(d, &mut iter_st, None, None, false));
                if let (Some(dec_expr), Some(d0)) = (decreases, &dec_before) {
                    self.check_vc(
                        "V007",
                        self.mir.check_id_at(*span, CheckKind::LoopFuel),
                        dec_expr.span,
                        &iter_st.assumptions,
                        &Formula::ge(d0.clone(), Term::c(0)),
                        "loop decreases measure may be negative",
                        None,
                    );
                }

                let iter_flow = self.exec_block(body, &mut iter_st);
                let back_edge_span =
                    Span::new(body.span.file, body.span.end.saturating_sub(1), body.span.end);
                if matches!(iter_flow, ExecFlow::Normal(_)) {
                    for inv in invariants {
                        let g = self.eval_spec_formula(inv, &mut iter_st, None, None, false);
                        self.check_vc(
                            "V006",
                            None,
                            back_edge_span,
                            &iter_st.assumptions,
                            &g,
                            "loop invariant may not be preserved by loop body",
                            None,
                        );
                    }
                    if let (Some(dec_expr), Some(d0)) = (decreases, dec_before) {
                        let d1 = self.eval_spec_term(dec_expr, &mut iter_st, None, None, false);
                        self.check_vc(
                            "V007",
                            self.mir.check_id_at(*span, CheckKind::LoopFuel),
                            dec_expr.span,
                            &iter_st.assumptions,
                            &Formula::lt(d1, d0),
                            "loop decreases measure does not strictly decrease",
                            Some("ensure loop progress updates the decreases measure on every iteration"),
                        );
                    }
                }

                // 4. After loop: assume `!cond` (invariants remain assumed).
                let exit_cond = self.exec_cond_formula(cond, st);
                st.assumptions.push(Formula::not(exit_cond));
                ExecFlow::Normal(None)
            }
            Stmt::For {
                var,
                iter_lo,
                iter_hi: Some((hi, inclusive)),
                invariants,
                body,
                ..
            } => {
                let lo_t = self.exec_scalar(iter_lo, st);
                let hi_raw = self.exec_scalar(hi, st);
                let hi_t = if *inclusive {
                    Term::add(hi_raw, Term::c(1))
                } else {
                    hi_raw
                };

                // Check invariants on entry.
                for inv in invariants {
                    let g = self.eval_spec_formula(inv, st, None, None, false);
                    self.check_vc(
                        "V006",
                        None,
                        inv.span,
                        &st.assumptions,
                        &g,
                        "for-loop invariant may not hold on entry",
                        None,
                    );
                }

                // Determine modified paths — preserve disjoint struct array fields (§6.5, Ledger `genesis`)!
                let mod_paths = collect_modified_field_paths(body);
                for (root, field_opt) in &mod_paths {
                    match field_opt {
                        Some(field_name) => {
                            if let Some(SymVal::Seq {
                                field_arrs, ..
                            }) = st.env.get_mut(root)
                            {
                                if field_arrs.contains_key(field_name) {
                                    let fresh = Term::var(format!("__{root}_{field_name}_after_for"));
                                    field_arrs.insert(field_name.clone(), fresh);
                                }
                            }
                        }
                        None => {
                            if let Some(ty) = st.types.get(root).cloned() {
                                let fv = self.fresh_sym_for_ty(&format!("{root}_for"), &ty, st);
                                st.env.insert(root.clone(), fv);
                            }
                        }
                    }
                }
                for inv in invariants {
                    let f = self.eval_spec_formula(inv, st, None, None, false);
                    st.assumptions.push(f);
                }

                // Verify arbitrary iteration `lo <= var < hi`.
                let mut iter_st = st.clone();
                let iv = Term::var(var.name.clone());
                iter_st.env.insert(var.name.clone(), SymVal::Scalar(iv.clone()));
                iter_st.types.insert(var.name.clone(), Ty::Usize);
                iter_st.assumptions.push(Formula::le(lo_t, iv.clone()));
                iter_st.assumptions.push(Formula::lt(iv, hi_t));

                let iter_flow = self.exec_block(body, &mut iter_st);
                if matches!(iter_flow, ExecFlow::Normal(_)) {
                    let back_span =
                        Span::new(body.span.file, body.span.end.saturating_sub(1), body.span.end);
                    for inv in invariants {
                        let g = self.eval_spec_formula(inv, &mut iter_st, None, None, false);
                        self.check_vc(
                            "V006",
                            None,
                            back_span,
                            &iter_st.assumptions,
                            &g,
                            "for-loop invariant may not be preserved",
                            None,
                        );
                    }
                }
                ExecFlow::Normal(None)
            }
            Stmt::Return(val, span) => {
                let rv = val.as_ref().map(|e| self.exec_expr(e, st));
                self.check_normal_exit(st, rv.as_ref(), *span);
                ExecFlow::Diverged
            }
            Stmt::Fail(err_expr, span) => {
                let ev = self.exec_expr(err_expr, st);
                self.check_failure_exit(st, Some(&ev), *span);
                ExecFlow::Diverged
            }
            Stmt::Assert(e, span) => {
                let goal = self.eval_spec_formula(e, st, None, None, false);
                self.check_vc(
                    "V002",
                    self.mir.check_id_at(*span, CheckKind::Assert),
                    *span,
                    &st.assumptions,
                    &goal,
                    "assertion could not be proved",
                    None,
                );
                st.assumptions.push(goal);
                ExecFlow::Normal(None)
            }
            Stmt::Block(b) => self.exec_block(b, st),
            Stmt::Break(_) | Stmt::Continue(_) => ExecFlow::Diverged,
            _ => ExecFlow::Normal(None),
        }
    }

    fn exec_expr(&mut self, expr: &Expr, st: &mut SymState) -> SymVal {
        match &expr.kind {
            ExprKind::Lit(lit) => match lit {
                Literal::Int(v, _) => SymVal::Scalar(Term::c(*v as i128)),
                Literal::Bool(b) => SymVal::Scalar(Term::c(i128::from(*b))),
                Literal::Char(c, _) => SymVal::Scalar(Term::c(*c as i128)),
                _ => SymVal::Scalar(st.fresh_var("lit")),
            },
            ExprKind::Ident(id) => {
                if let Some(v) = st.env.get(&id.name) {
                    v.clone()
                } else if let Some(c) = self.pkg.consts.get(&id.name) {
                    if let ConstVal::Int(n) = c.val {
                        SymVal::Scalar(Term::c(n))
                    } else {
                        SymVal::Scalar(Term::var(id.name.clone()))
                    }
                } else {
                    SymVal::Scalar(Term::var(id.name.clone()))
                }
            }
            ExprKind::DotIdent(id) => SymVal::EnumTag(Term::c(self.tag_of(&id.name))),
            ExprKind::Paren(e) => self.exec_expr(e, st),
            ExprKind::ArrayList(elems) => {
                let len_term = Term::c(elems.len() as i128);
                let ety = elems
                    .first()
                    .map(|e| self.infer_expr_ty(e, st))
                    .unwrap_or(Ty::Unknown);
                let mut arr = Term::repeat(Term::c(0), len_term.clone());
                for (i, e) in elems.iter().enumerate() {
                    let ev = self.exec_scalar(e, st);
                    arr = Term::store(arr, Term::c(i as i128), ev);
                }
                SymVal::Seq {
                    len: len_term,
                    elem_ty: ety,
                    scalar_arr: Some(arr),
                    field_arrs: BTreeMap::new(),
                }
            }
            ExprKind::ArrayRepeat { elem, len } => {
                let ev = self.exec_expr(elem, st);
                let lv = self.exec_scalar(len, st);
                let ety = self.infer_expr_ty(elem, st);
                match ev {
                    SymVal::Struct { fields, .. } => {
                        let mut field_arrs = BTreeMap::new();
                        flatten_struct_repeat(&fields, "", &lv, &mut field_arrs);
                        SymVal::Seq {
                            len: lv,
                            elem_ty: ety,
                            scalar_arr: None,
                            field_arrs,
                        }
                    }
                    other => SymVal::Seq {
                        len: lv.clone(),
                        elem_ty: ety,
                        scalar_arr: Some(Term::repeat(
                            other.as_scalar().cloned().unwrap_or(Term::c(0)),
                            lv,
                        )),
                        field_arrs: BTreeMap::new(),
                    },
                }
            }
            ExprKind::StructLit { head, fields } => {
                let (ty_name, bracket_args) = match &head.kind {
                    ExprKind::Ident(id) => {
                        let nm = if id.name == "Self" {
                            self.func.owner_type.clone().unwrap_or_else(|| "Self".into())
                        } else {
                            id.name.clone()
                        };
                        (nm, None)
                    }
                    ExprKind::Bracket { base, args } => {
                        let nm = match &base.kind {
                            ExprKind::Ident(id) => {
                                if id.name == "Self" {
                                    self.func.owner_type.clone().unwrap_or_else(|| "Self".into())
                                } else {
                                    id.name.clone()
                                }
                            }
                            _ => "Struct".into(),
                        };
                        (nm, Some(args.as_slice()))
                    }
                    _ => ("Struct".into(), None),
                };
                let mut map = BTreeMap::new();
                for f in fields {
                    let v = if let Some(ve) = &f.value {
                        self.exec_expr(ve, st)
                    } else {
                        st.env
                            .get(&f.name.name)
                            .cloned()
                            .unwrap_or_else(|| SymVal::Scalar(Term::var(f.name.name.clone())))
                    };
                    map.insert(f.name.name.clone(), v);
                }
                let sv = SymVal::Struct {
                    ty_name: ty_name.clone(),
                    fields: map,
                };
                // Check Σ-type dependent field `where` clauses & ghost-indexed invariants (V012),
                // and plain struct invariants (V008)!
                if let Some(s) = self.pkg.structs.get(&ty_name).cloned() {
                    let has_ghost_idx = s.tparams.iter().any(|tp| tp.is_ghost_index);
                    let has_field_dep = s.fields.iter().any(|f| {
                        f.where_clause.is_some() || matches!(f.ty, Ty::Refinement { .. })
                    });
                    if has_ghost_idx || has_field_dep {
                        let mut sub = st.clone();
                        if let Some(bargs) = bracket_args {
                            for (tp, arg) in s.tparams.iter().zip(bargs.iter()) {
                                if tp.is_const || tp.is_ghost_index {
                                    if let IndexArg::Expr(e) = arg {
                                        let mut tmp = st.clone();
                                        let t = self.eval_spec_term(e, &mut tmp, None, None, false);
                                        sub.env.insert(tp.name.clone(), SymVal::Scalar(t));
                                    }
                                }
                            }
                        }
                        sub.env.insert("self".into(), sv.clone());
                        let mut local_assump = st.assumptions.clone();
                        if let SymVal::Struct { fields: fmap, .. } = &sv {
                            for fd in &s.fields {
                                if let Some(fv) = fmap.get(&fd.name) {
                                    self.check_dependent_ty(
                                        fv,
                                        &fd.ty,
                                        fd.ty_ast.as_ref(),
                                        &sub,
                                        &local_assump,
                                        expr.span,
                                        &format!("{}.{}", ty_name, fd.name),
                                    );
                                    sub.env.insert(fd.name.clone(), fv.clone());
                                    if let Some(w) = &fd.where_clause {
                                        let goal = self.eval_spec_formula(w, &mut sub, None, None, false);
                                        self.check_vc(
                                            "V012",
                                            None,
                                            expr.span,
                                            &local_assump,
                                            &goal,
                                            format!(
                                                "dependent field '{}.{}' where clause may not hold",
                                                ty_name, fd.name
                                            ),
                                            None,
                                        );
                                        local_assump.push(goal);
                                    }
                                }
                            }
                        }
                        for inv in &s.invariants {
                            let goal = self.eval_spec_formula(inv, &mut sub, None, None, false);
                            let code = if has_ghost_idx { "V012" } else { "V008" };
                            self.check_vc(
                                code,
                                None,
                                expr.span,
                                &local_assump,
                                &goal,
                                format!("struct '{}' invariant may not hold", ty_name),
                                None,
                            );
                        }
                    } else {
                        self.check_struct_invariant(&ty_name, &sv, st, expr.span);
                    }
                }
                sv
            }
            ExprKind::Field { base, field } => {
                let bv = self.exec_expr(base, st);
                match bv {
                    SymVal::Seq { len, .. } if field.name == "len" => SymVal::Scalar(len),
                    SymVal::Struct { mut fields, .. } => fields
                        .remove(&field.name)
                        .unwrap_or_else(|| SymVal::Scalar(st.fresh_var(&field.name))),
                    _ => SymVal::Scalar(st.fresh_var(&field.name)),
                }
            }
            ExprKind::Bracket { base, args } => {
                // Generic instantiation head like `RingBuf[u32, 4]`.
                if let ExprKind::Ident(id) = &base.kind {
                    if self.pkg.structs.contains_key(&id.name) {
                        return SymVal::Scalar(Term::var(id.name.clone()));
                    }
                }
                let bv = self.exec_expr(base, st);
                let SymVal::Seq {
                    len,
                    elem_ty,
                    scalar_arr,
                    field_arrs,
                } = bv
                else {
                    return SymVal::Scalar(st.fresh_var("idx"));
                };
                match &args[0] {
                    IndexArg::Expr(ix) => {
                        let it = self.exec_scalar(ix, st);
                        // V005: bounds check `0 <= idx < len`!
                        self.check_vc(
                            "V005",
                            self.mir.check_id_at(expr.span, CheckKind::Bounds),
                            expr.span,
                            &st.assumptions,
                            &Formula::and(vec![
                                Formula::ge(it.clone(), Term::c(0)),
                                Formula::lt(it.clone(), len),
                            ]),
                            "array/slice index out of bounds",
                            None,
                        );
                        self.read_seq_elem(&elem_ty, scalar_arr.as_ref(), &field_arrs, &it, st)
                    }
                    IndexArg::Range { lo, hi, inclusive, .. } => {
                        let lt = lo
                            .as_ref()
                            .map(|e| self.exec_scalar(e, st))
                            .unwrap_or(Term::c(0));
                        let ht_raw = hi
                            .as_ref()
                            .map(|e| self.exec_scalar(e, st))
                            .unwrap_or_else(|| len.clone());
                        let ht = if *inclusive {
                            Term::add(ht_raw, Term::c(1))
                        } else {
                            ht_raw
                        };
                        // V005: slice bounds `0 <= lo <= hi <= len`!
                        self.check_vc(
                            "V005",
                            self.mir.check_id_at(expr.span, CheckKind::Bounds),
                            expr.span,
                            &st.assumptions,
                            &Formula::and(vec![
                                Formula::ge(lt.clone(), Term::c(0)),
                                Formula::le(lt.clone(), ht.clone()),
                                Formula::le(ht.clone(), len),
                            ]),
                            "slice bounds may exceed container length",
                            Some("require hi <= src.len and lo <= hi before slicing"),
                        );
                        SymVal::Seq {
                            len: Term::sub(ht, lt),
                            elem_ty,
                            scalar_arr,
                            field_arrs,
                        }
                    }
                }
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Neg => {
                    let t = self.exec_scalar(inner, st);
                    SymVal::Scalar(Term::neg(t))
                }
                UnaryOp::Copy => self.exec_expr(inner, st),
                UnaryOp::Not => {
                    let f = self.exec_cond_formula(inner, st);
                    let res = st.fresh_var("not");
                    st.assumptions.push(Formula::or(vec![
                        Formula::and(vec![f.clone(), Formula::eq(res.clone(), Term::c(0))]),
                        Formula::and(vec![Formula::not(f), Formula::eq(res.clone(), Term::c(1))]),
                    ]));
                    SymVal::Scalar(res)
                }
                UnaryOp::Try => {
                    // Check failure exit along the error path of `try` (V003 — catches M15!)
                    // and then assume the callee's success `ensures`!
                    self.exec_try_call(inner, expr.span, st)
                }
                UnaryOp::BitNot => SymVal::Scalar(st.fresh_var("bitnot")),
            },
            ExprKind::Binary { op, left, right } => {
                // Bit-packing normalization rule (§6.3, V010 — catches M18!):
                // `(x << k) | y` normalizes to `x * 2^k + y` WITH side condition `0 <= y < 2^k` (V010)!
                if *op == BinOp::BitOr {
                    if let Some(packed) = self.try_bit_pack_norm(left, right, expr.span, st) {
                        return SymVal::Scalar(packed);
                    }
                }

                let lt = self.exec_scalar(left, st);
                let rt = self.exec_scalar(right, st);
                let res_ty = self.infer_expr_ty(expr, st);
                match op {
                    BinOp::Add => {
                        let sum = Term::add(lt, rt);
                        self.check_arith_bounds(&sum, &res_ty, expr.span, st);
                        SymVal::Scalar(sum)
                    }
                    BinOp::Sub => {
                        let diff = Term::sub(lt, rt);
                        self.check_arith_bounds(&diff, &res_ty, expr.span, st);
                        SymVal::Scalar(diff)
                    }
                    BinOp::Mul => {
                        let prod = match (&lt, &rt) {
                            (Term::Const(a), _) => Term::mul_const(rt, *a),
                            (_, Term::Const(b)) => Term::mul_const(lt, *b),
                            _ => st.fresh_var("mul"),
                        };
                        self.check_arith_bounds(&prod, &res_ty, expr.span, st);
                        SymVal::Scalar(prod)
                    }
                    BinOp::Shl => {
                        if let Term::Const(k) = rt {
                            let width = res_ty.bit_width().unwrap_or(64) as i128;
                            self.check_vc(
                                "V004",
                                self.mir.check_id_at(expr.span, CheckKind::ShiftRange),
                                expr.span,
                                &st.assumptions,
                                &Formula::and(vec![
                                    Formula::ge(Term::c(k), Term::c(0)),
                                    Formula::lt(Term::c(k), Term::c(width)),
                                ]),
                                "shift amount out of bit-width range",
                                None,
                            );
                            if (0..63).contains(&k) {
                                let factor = 1i128 << (k as u32);
                                let shifted = Term::mul_const(lt, factor);
                                self.check_arith_bounds(&shifted, &res_ty, expr.span, st);
                                return SymVal::Scalar(shifted);
                            }
                        }
                        SymVal::Scalar(st.fresh_var("shl"))
                    }
                    BinOp::Div | BinOp::Rem => {
                        self.check_vc(
                            "V004",
                            self.mir.check_id_at(expr.span, CheckKind::DivZero),
                            expr.span,
                            &st.assumptions,
                            &Formula::ne(rt, Term::c(0)),
                            "possible division or remainder by zero",
                            None,
                        );
                        SymVal::Scalar(st.fresh_var("div"))
                    }
                    _ => SymVal::Scalar(st.fresh_var("bin")),
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let cf = self.exec_cond_formula(cond, st);
                let mut t_st = st.clone();
                t_st.assumptions.push(cf.clone());
                let tv = match self.exec_block(then_block, &mut t_st) {
                    ExecFlow::Normal(Some(v)) => v,
                    _ => SymVal::Scalar(st.fresh_var("then")),
                };
                let mut e_st = st.clone();
                e_st.assumptions.push(Formula::not(cf.clone()));
                let ev = match else_branch.as_ref() {
                    ElseBranch::Block(b) => match self.exec_block(b, &mut e_st) {
                        ExecFlow::Normal(Some(v)) => v,
                        _ => SymVal::Scalar(st.fresh_var("else")),
                    },
                    ElseBranch::If(e) => self.exec_expr(e, &mut e_st),
                };
                match (tv.as_scalar(), ev.as_scalar()) {
                    (Some(a), Some(b)) => {
                        SymVal::Scalar(Term::Ite(Box::new(cf), Box::new(a.clone()), Box::new(b.clone())))
                    }
                    _ => tv,
                }
            }
            ExprKind::AtCall { func, args } => {
                for a in args {
                    let _ = self.exec_expr(&a.expr, st);
                }
                // `@wrap_add` / `@wrap_sub` / `@wrap_mul` wrap modulo 2^W — never overflow (V004)!
                let res_ty = args
                    .first()
                    .map(|a| self.infer_expr_ty(&a.expr, st))
                    .unwrap_or(Ty::U8);
                let v = st.fresh_var(&format!("{func:?}"));
                self.assume_type_bounds(&v, &res_ty, &mut st.assumptions);
                SymVal::Scalar(v)
            }
            ExprKind::Call { callee, args } => self.exec_call(callee, args, expr.span, st, false),
            _ => SymVal::Scalar(st.fresh_var("expr")),
        }
    }

    /// Bit-packing normalization rule (§6.3, V010):
    /// `(x << k) | y` rewrites to `x * 2^k + y` iff `0 <= y < 2^k` (checked as V010!).
    fn try_bit_pack_norm(
        &mut self,
        left: &Expr,
        right: &Expr,
        span: Span,
        st: &mut SymState,
    ) -> Option<Term> {
        let inner_l = unwrap_paren(left);
        if let ExprKind::Binary {
            op: BinOp::Shl,
            left: shift_lhs,
            right: shift_amt,
        } = &inner_l.kind
        {
            if let ExprKind::Lit(Literal::Int(k, _)) = &shift_amt.kind {
                if *k < 63 {
                    let x = self.exec_scalar(shift_lhs, st);
                    let y = self.exec_scalar(right, st);
                    let pow2 = 1i128 << (*k as u32);
                    // V010 normalization side condition: `0 <= y < 2^k`!
                    self.check_vc(
                        "V010",
                        None,
                        span,
                        &st.assumptions,
                        &Formula::and(vec![
                            Formula::ge(y.clone(), Term::c(0)),
                            Formula::lt(y.clone(), Term::c(pow2)),
                        ]),
                        format!(
                            "bit-packing normalization requires right operand < 2^{k} ({pow2})"
                        ),
                        Some("widen the shift amount or mask the right operand so bits do not overlap"),
                    );
                    let packed = Term::add(Term::mul_const(x, pow2), y);
                    let res_ty = self.infer_expr_ty(left, st);
                    self.check_arith_bounds(&packed, &res_ty, span, st);
                    return Some(packed);
                }
            }
        }
        None
    }

    fn exec_try_call(&mut self, inner: &Expr, try_span: Span, st: &mut SymState) -> SymVal {
        // 1. Check callee preconditions & generate failure path check!
        if let ExprKind::Call { callee, args } = &inner.kind {
            let ret = self.exec_call(callee, args, inner.span, st, true);
            // On the error path of `try`, the current function fails with widened error!
            self.check_failure_exit(st, None, try_span);
            return ret;
        }
        let v = self.exec_expr(inner, st);
        self.check_failure_exit(st, None, try_span);
        v
    }

    fn exec_call(
        &mut self,
        callee: &Expr,
        args: &[Arg],
        span: Span,
        st: &mut SymState,
        is_try_unwrapped: bool,
    ) -> SymVal {
        // Method / associated call.
        if let ExprKind::Field { base, field } = &callee.kind {
            // `.expect("reason")` (V011).
            if field.name == "expect" {
                let recv = self.exec_expr(base, st);
                if let Some(cid) = self.mir.check_id_at(span, CheckKind::Expect) {
                    self.cert.total_vcs += 1;
                    self.cert.proved_vcs += 1;
                    self.cert.certified_checks.insert(cid);
                }
                return recv;
            }
            // `u32.exact(x)` checked narrowing conversion (V004).
            if let ExprKind::Ident(ty_id) = &base.kind {
                if field.name == "exact" && args.len() == 1 {
                    let av = self.exec_scalar(&args[0].expr, st);
                    if let Some(target_ty) = prim_ty_from_name(&ty_id.name) {
                        self.check_arith_bounds(&av, &target_ty, span, st);
                    }
                    return SymVal::Scalar(av);
                }
            }
            // Generic associated call like `RingBuf[u32, 4].new(0)`.
            if let ExprKind::Bracket {
                base: ty_base,
                args: targs,
            } = &base.kind
            {
                if let ExprKind::Ident(ty_id) = &ty_base.kind {
                    if let Some(m) = self.pkg.lookup_method(&ty_id.name, &field.name).cloned() {
                        let arg_vals: Vec<SymVal> =
                            args.iter().map(|a| self.exec_expr(&a.expr, st)).collect();
                        let mut const_bind = BTreeMap::new();
                        for (tp, ta) in m.owner_tparams.iter().zip(targs.iter()) {
                            if tp.is_const {
                                if let IndexArg::Expr(e) = ta {
                                    const_bind.insert(tp.name.clone(), self.exec_scalar(e, st));
                                }
                            }
                        }
                        return self.apply_callee_summary(
                            &m,
                            None,
                            &arg_vals,
                            args,
                            &const_bind,
                            span,
                            st,
                            is_try_unwrapped,
                        );
                    }
                }
            }

            // Instance method call: `self.slot(i)`, `r.push(...)`, `auth.approves(...)`.
            let recv_sv = self.exec_expr(base, st);
            let arg_vals: Vec<SymVal> = args.iter().map(|a| self.exec_expr(&a.expr, st)).collect();
            if let SymVal::Struct { ref ty_name, .. } = recv_sv {
                if let Some(m) = self.pkg.lookup_method(ty_name, &field.name).cloned() {
                    let res = self.apply_callee_summary(
                        &m,
                        Some((base, recv_sv)),
                        &arg_vals,
                        args,
                        &BTreeMap::new(),
                        span,
                        st,
                        is_try_unwrapped,
                    );
                    return res;
                }
            }
            return SymVal::Scalar(st.fresh_var(&field.name));
        }

        // Direct call: `usize(hi)`, `validate(...)`, `apply(...)`, `be16(...)`, `parse_frame(...)`.
        if let ExprKind::Ident(id) = &callee.kind {
            if let Some(prim) = prim_ty_from_name(&id.name) {
                if args.len() == 1 {
                    let av = self.exec_scalar(&args[0].expr, st);
                    self.assume_type_bounds(&av, &prim, &mut st.assumptions);
                    return SymVal::Scalar(av);
                }
            }
            if let Some(f) = self.pkg.lookup_fn(&id.name).cloned() {
                let arg_vals: Vec<SymVal> =
                    args.iter().map(|a| self.exec_expr(&a.expr, st)).collect();
                return self.apply_callee_summary(
                    &f,
                    None,
                    &arg_vals,
                    args,
                    &BTreeMap::new(),
                    span,
                    st,
                    is_try_unwrapped,
                );
            }
        }

        SymVal::Scalar(st.fresh_var("call"))
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_callee_summary(
        &mut self,
        callee: &FnInfo,
        recv: Option<(&Expr, SymVal)>,
        arg_vals: &[SymVal],
        raw_args: &[Arg],
        const_bind: &BTreeMap<String, Term>,
        span: Span,
        st: &mut SymState,
        _is_try_unwrapped: bool,
    ) -> SymVal {
        let mut call_st = st.clone();
        for (k, v) in const_bind {
            call_st.env.insert(k.clone(), SymVal::Scalar(v.clone()));
        }

        let mut param_start = 0usize;
        if let Some((_, ref rsv)) = recv {
            if callee.params.first().is_some_and(|p| p.name == "self") {
                call_st.env.insert("self".into(), rsv.clone());
                param_start = 1;
            }
        }
        for (p, av) in callee.params[param_start..].iter().zip(arg_vals.iter()) {
            call_st.env.insert(p.name.clone(), av.clone());
        }
        call_st.old_env = call_st.env.clone();

        // 1. Verify callee `requires` (V001 — catches M03 & M12!).
        for req in callee.clauses.iter().filter(|c| c.kind == ClauseKind::Requires) {
            let goal = self.eval_spec_formula(&req.expr, &mut call_st, None, None, false);
            self.check_vc(
                "V001",
                None,
                span,
                &st.assumptions,
                &goal,
                format!("precondition of '{}' may not hold at call site", callee.key),
                None,
            );
        }
        // 1b. R83: Verify callee Π-type dependent parameter types & `where` clauses (V012)!
        for (p, av) in callee.params[param_start..].iter().zip(arg_vals.iter()) {
            self.check_dependent_ty(
                av,
                &p.ty,
                p.ty_ast.as_ref(),
                &call_st,
                &st.assumptions,
                span,
                &format!("parameter '{}' of '{}'", p.name, callee.key),
            );
            if let Some(w) = &p.where_clause {
                let goal = self.eval_spec_formula(w, &mut call_st, None, None, false);
                self.check_vc(
                    "V012",
                    None,
                    span,
                    &st.assumptions,
                    &goal,
                    format!(
                        "dependent parameter '{}' where clause of '{}' may not hold at call site",
                        p.name, callee.key
                    ),
                    None,
                );
            }
        }

        // 2. For small pure helper methods with no `inout` (like `slot` or `at` or `len`),
        //    we can compute the exact symbolic return value (inlining pure expression!) OR use summary!
        let has_inout = callee.params.iter().any(|p| p.mode == Mode::Inout);
        let ok_ty = match &callee.ret.ty {
            Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
            other => other.clone(),
        };

        // Update any `inout` arguments (including `inout self`) with fresh post-state symbols!
        if has_inout {
            if let Some((base_expr, _)) = recv {
                if callee.params.first().is_some_and(|p| p.mode == Mode::Inout) {
                    let ty = callee.params[0].ty.clone();
                    let new_self = self.fresh_sym_for_ty(&format!("self_after_{}", callee.name), &ty, st);
                    call_st.env.insert("self".into(), new_self.clone());
                    self.assign_place(base_expr, new_self, st, span);
                }
            }
            for (p, a) in callee.params[param_start..].iter().zip(raw_args.iter()) {
                if p.mode == Mode::Inout {
                    let new_p = self.fresh_sym_for_ty(
                        &format!("{}_after_{}", p.name, callee.name),
                        &p.ty,
                        st,
                    );
                    call_st.env.insert(p.name.clone(), new_p.clone());
                    self.assign_place(&a.expr, new_p, st, span);
                }
            }
        }

        // Inline pure 1-expression helper (`slot`, `at`, `len`) when exact symbolic expression helps callers!
        let ret_sv = if !has_inout && matches!(callee.name.as_str(), "slot" | "at" | "len") {
            if let Some(body) = &callee.body {
                if let Some(exact) = self.eval_pure_body_as_sym(body, &mut call_st) {
                    exact
                } else {
                    self.fresh_sym_for_ty(&format!("res_{}_{}", callee.name, st.fresh_counter), &ok_ty, st)
                }
            } else {
                self.fresh_sym_for_ty(&format!("res_{}_{}", callee.name, st.fresh_counter), &ok_ty, st)
            }
        } else {
            st.fresh_counter += 1;
            self.fresh_sym_for_ty(&format!("res_{}_{}", callee.name, st.fresh_counter), &ok_ty, st)
        };

        // 3. Assume callee `ensures` postconditions in caller state!
        call_st.env.insert("result".into(), ret_sv.clone());
        for ens in callee.clauses.iter().filter(|c| c.kind == ClauseKind::Ensures) {
            let f = self.eval_spec_formula(&ens.expr, &mut call_st, Some(&ret_sv), None, false);
            st.assumptions.push(f);
        }
        // 3b. R83: Assume callee Π-type dependent return type & `where` clause in caller state!
        let pre_len = call_st.assumptions.len();
        self.assume_dependent_ty(&ret_sv, &ok_ty, callee.ret.ty_ast.as_ref(), &mut call_st);
        for a in call_st.assumptions.iter().skip(pre_len) {
            st.assumptions.push(a.clone());
        }
        if let Some(w) = &callee.ret.where_clause {
            if let Some(b) = &callee.ret.binder {
                call_st.env.insert(b.clone(), ret_sv.clone());
            }
            let f = self.eval_spec_formula(w, &mut call_st, Some(&ret_sv), None, false);
            st.assumptions.push(f);
        }

        ret_sv
    }

    fn eval_pure_body_as_sym(&self, body: &Block, st: &mut SymState) -> Option<SymVal> {
        let mut last_val = None;
        for (idx, stmt) in body.stmts.iter().enumerate() {
            match stmt {
                Stmt::Let { pattern, init, .. } => {
                    let v = self.eval_pure_expr_as_sym(init, st)?;
                    if let [PatAtom::Path { path, .. }] = pattern.atoms.as_slice() {
                        if let Some(id) = path.as_single() {
                            st.env.insert(id.name.clone(), v);
                        }
                    }
                }
                Stmt::If {
                    cond,
                    then_block,
                    else_branch: Some(eb),
                    ..
                } if idx + 1 == body.stmts.len() && body.tail.is_none() => {
                    let cf = self.eval_spec_formula(cond, st, None, None, false);
                    let tv = self.eval_pure_body_as_sym(then_block, &mut st.clone())?;
                    let ev = match eb {
                        StmtElse::Block(b) => self.eval_pure_body_as_sym(b, &mut st.clone())?,
                        StmtElse::If(s) => self.eval_pure_stmt_if_as_sym(s, &mut st.clone())?,
                    };
                    last_val = Some(Self::merge_sym_val(&cf, &tv, &ev));
                }
                _ => return None,
            }
        }
        if let Some(t) = &body.tail {
            self.eval_pure_expr_as_sym(t, st)
        } else {
            last_val
        }
    }

    fn eval_pure_stmt_if_as_sym(&self, stmt: &Stmt, st: &mut SymState) -> Option<SymVal> {
        if let Stmt::If {
            cond,
            then_block,
            else_branch: Some(eb),
            ..
        } = stmt
        {
            let cf = self.eval_spec_formula(cond, st, None, None, false);
            let tv = self.eval_pure_body_as_sym(then_block, &mut st.clone())?;
            let ev = match eb {
                StmtElse::Block(b) => self.eval_pure_body_as_sym(b, &mut st.clone())?,
                StmtElse::If(s) => self.eval_pure_stmt_if_as_sym(s, &mut st.clone())?,
            };
            Some(Self::merge_sym_val(&cf, &tv, &ev))
        } else {
            None
        }
    }

    fn eval_pure_expr_as_sym(&self, expr: &Expr, st: &mut SymState) -> Option<SymVal> {
        match &expr.kind {
            ExprKind::Lit(Literal::Int(v, _)) => Some(SymVal::Scalar(Term::c(*v as i128))),
            ExprKind::Ident(id) => st.env.get(&id.name).cloned(),
            ExprKind::Paren(e) => self.eval_pure_expr_as_sym(e, st),
            ExprKind::Field { base, field } => {
                let b = self.eval_pure_expr_as_sym(base, st)?;
                match b {
                    SymVal::Struct { fields, .. } => fields.get(&field.name).cloned(),
                    SymVal::Seq { len, .. } if field.name == "len" => Some(SymVal::Scalar(len)),
                    _ => None,
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.eval_pure_expr_as_sym(left, st)?.as_scalar()?.clone();
                let r = self.eval_pure_expr_as_sym(right, st)?.as_scalar()?.clone();
                match op {
                    BinOp::Add => Some(SymVal::Scalar(Term::add(l, r))),
                    BinOp::Sub => Some(SymVal::Scalar(Term::sub(l, r))),
                    _ => None,
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let cf = self.eval_spec_formula(cond, st, None, None, false);
                let tv = self.eval_pure_body_as_sym(then_block, &mut st.clone())?.as_scalar()?.clone();
                let ev = match else_branch.as_ref() {
                    ElseBranch::Block(b) => self.eval_pure_body_as_sym(b, &mut st.clone())?.as_scalar()?.clone(),
                    ElseBranch::If(e) => self.eval_pure_expr_as_sym(e, &mut st.clone())?.as_scalar()?.clone(),
                };
                Some(SymVal::Scalar(Term::Ite(Box::new(cf), Box::new(tv), Box::new(ev))))
            }
            ExprKind::Bracket { base, args } if args.len() == 1 => {
                let b = self.eval_pure_expr_as_sym(base, st)?;
                let IndexArg::Expr(ix) = &args[0] else {
                    return None;
                };
                let it = self.eval_pure_expr_as_sym(ix, st)?.as_scalar()?.clone();
                if let SymVal::Seq {
                    scalar_arr: Some(arr),
                    ..
                } = b
                {
                    return Some(SymVal::Scalar(Term::select(arr, it)));
                }
                None
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(id) = &callee.kind {
                    if prim_ty_from_name(&id.name).is_some() && args.len() == 1 {
                        return self.eval_pure_expr_as_sym(&args[0].expr, st);
                    }
                }
                if let ExprKind::Field { base, field } = &callee.kind {
                    let b = self.eval_pure_expr_as_sym(base, st)?;
                    if let SymVal::Struct { ref ty_name, .. } = b {
                        if let Some(m) = self.pkg.lookup_method(ty_name, &field.name) {
                            let mut sub = st.clone();
                            sub.env.insert("self".into(), b);
                            for (p, a) in m.params.iter().skip(1).zip(args.iter()) {
                                let av = self.eval_pure_expr_as_sym(&a.expr, st)?;
                                sub.env.insert(p.name.clone(), av);
                            }
                            return m
                                .body
                                .as_ref()
                                .and_then(|blk| self.eval_pure_body_as_sym(blk, &mut sub));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn check_normal_exit(&mut self, st: &SymState, ret_val: Option<&SymVal>, span: Span) {
        // 1. Check struct invariants on every `inout` struct parameter (V008)!
        for p in &self.func.params {
            if p.mode == Mode::Inout {
                if let Ty::Struct { name, .. } = &p.ty {
                    if let Some(sv) = st.env.get(&p.name) {
                        self.check_struct_invariant(name, sv, st, span);
                    }
                }
            }
        }
        // 2. Verify every `ensures` postcondition (V002 — catches M08 & M13!).
        let mut exit_st = st.clone();
        if let Some(rv) = ret_val {
            exit_st.env.insert("result".into(), rv.clone());
        }
        // 1b. R83: Check dependent return type & return `where` clause (V012)!
        if let Some(rv) = ret_val {
            let ret_ok_ty = match &self.func.ret.ty {
                Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
                other => other.clone(),
            };
            self.check_dependent_ty(
                rv,
                &ret_ok_ty,
                self.func.ret.ty_ast.as_ref(),
                &exit_st,
                &st.assumptions,
                span,
                &format!("return value of '{}'", self.func.key),
            );
            if let Some(w) = &self.func.ret.where_clause {
                if let Some(b) = &self.func.ret.binder {
                    exit_st.env.insert(b.clone(), rv.clone());
                }
                let goal = self.eval_spec_formula(w, &mut exit_st, Some(rv), None, false);
                self.check_vc(
                    "V012",
                    None,
                    span,
                    &st.assumptions,
                    &goal,
                    format!(
                        "dependent return where clause of '{}' may not hold",
                        self.func.key
                    ),
                    None,
                );
            }
        }
        for c in &self.func.clauses {
            if c.kind == ClauseKind::Ensures {
                let goal = self.eval_spec_formula(&c.expr, &mut exit_st, ret_val, None, false);
                self.check_vc(
                    "V002",
                    None,
                    span,
                    &exit_st.assumptions,
                    &goal,
                    format!("postcondition of '{}' could not be proved", self.func.key),
                    None,
                );
            }
        }
    }

    fn check_failure_exit(&mut self, st: &SymState, err_val: Option<&SymVal>, span: Span) {
        // 1. Check struct invariants on every `inout` struct parameter even on failure exit (V008).
        for p in &self.func.params {
            if p.mode == Mode::Inout {
                if let Ty::Struct { name, .. } = &p.ty {
                    if let Some(sv) = st.env.get(&p.name) {
                        self.check_struct_invariant(name, sv, st, span);
                    }
                }
            }
        }

        // 2. Check §6.1 default failure frames `p == old(p)` (V003 — catches M04, M09, M15!).
        for pname in &self.func.default_failure_frames {
            if let (Some(cur), Some(old)) = (st.env.get(pname), st.old_env.get(pname)) {
                let eq_f = sym_val_equals(cur, old);
                self.check_vc(
                    "V003",
                    None,
                    span,
                    &st.assumptions,
                    &eq_f,
                    format!(
                        "default failure frame '{pname} == old({pname})' violated on failure exit"
                    ),
                    Some("mutate state only after all fallible checks, or write an explicit 'ensures err' clause"),
                );
            }
        }

        // 3. Check explicit `ensures err` clauses (V003 — catches M05!).
        let mut err_st = st.clone();
        if let Some(ev) = err_val {
            err_st.env.insert("error".into(), ev.clone());
        }
        for c in &self.func.clauses {
            if c.kind == ClauseKind::EnsuresErr {
                let goal = self.eval_spec_formula(&c.expr, &mut err_st, None, err_val, false);
                self.check_vc(
                    "V003",
                    None,
                    span,
                    &err_st.assumptions,
                    &goal,
                    format!(
                        "failure postcondition ('ensures err') of '{}' may not hold",
                        self.func.key
                    ),
                    None,
                );
            }
        }
    }

    fn check_arith_bounds(&mut self, term: &Term, ty: &Ty, span: Span, st: &SymState) {
        let Some((lo, hi)) = ty.int_bounds() else {
            return;
        };
        let cid = self
            .mir
            .check_id_at(span, CheckKind::ArithOverflow)
            .or_else(|| self.mir.check_id_at(span, CheckKind::ExactCast));
        self.check_vc(
            "V004",
            cid,
            span,
            &st.assumptions,
            &Formula::and(vec![
                Formula::ge(term.clone(), Term::c(lo)),
                Formula::le(term.clone(), Term::c(hi)),
            ]),
            format!(
                "checked arithmetic may overflow '{}' ([{lo}, {hi}])",
                ty.display()
            ),
            Some("strengthen bounds or use @wrap_add/@wrap_sub/@wrap_mul if wraparound is intended"),
        );
    }

    fn check_place_bounds(&mut self, place: &Expr, st: &mut SymState) {
        match &place.kind {
            ExprKind::Field { base, .. } => self.check_place_bounds(base, st),
            ExprKind::Bracket { base, args } => {
                self.check_place_bounds(base, st);
                let bv = self.eval_sym_val(base, st);
                if let (SymVal::Seq { len, .. }, Some(IndexArg::Expr(ix))) = (bv, args.first()) {
                    let it = self.exec_scalar(ix, st);
                    self.check_vc(
                        "V005",
                        self.mir.check_id_at(place.span, CheckKind::Bounds),
                        place.span,
                        &st.assumptions,
                        &Formula::and(vec![
                            Formula::ge(it.clone(), Term::c(0)),
                            Formula::lt(it, len),
                        ]),
                        "array/slice destination index out of bounds",
                        None,
                    );
                }
            }
            _ => {}
        }
    }

    fn assign_place(&mut self, place: &Expr, new_val: SymVal, st: &mut SymState, span: Span) {
        match &place.kind {
            ExprKind::Ident(id) => {
                st.env.insert(id.name.clone(), new_val);
            }
            ExprKind::Field { base, field } => {
                // Handle struct-in-array field mutation: `accounts[i].balance = seed` or `l.accounts[src].balance -= amount`!
                if let ExprKind::Bracket {
                    base: arr_expr,
                    args,
                } = &base.kind
                {
                    if let Some(IndexArg::Expr(ix)) = args.first() {
                        let it = self.exec_scalar(ix, st);
                        let mut seq = self.eval_sym_val(arr_expr, st);
                        if let SymVal::Seq {
                            ref elem_ty,
                            ref mut field_arrs,
                            ..
                        } = seq
                        {
                            // Check element struct invariant on point update (Ledger `Account` invariant)!
                            if let Ty::Struct { name: elem_name, .. } = elem_ty {
                                let mut updated_elem =
                                    self.read_seq_elem(elem_ty, None, field_arrs, &it, st);
                                if let SymVal::Struct { ref mut fields, .. } = updated_elem {
                                    fields.insert(field.name.clone(), new_val.clone());
                                }
                                self.check_struct_invariant(elem_name, &updated_elem, st, span);
                            }
                            if let (Some(arr), Some(val_t)) =
                                (field_arrs.get(&field.name).cloned(), new_val.as_scalar().cloned())
                            {
                                field_arrs.insert(field.name.clone(), Term::store(arr, it, val_t));
                            }
                            self.assign_place(arr_expr, seq, st, span);
                            return;
                        }
                    }
                }
                let mut b = self.eval_sym_val(base, st);
                if let SymVal::Struct { ref mut fields, .. } = b {
                    fields.insert(field.name.clone(), new_val);
                    self.assign_place(base, b, st, span);
                }
            }
            ExprKind::Bracket { base, args } => {
                if let Some(IndexArg::Expr(ix)) = args.first() {
                    let it = self.exec_scalar(ix, st);
                    let mut seq = self.eval_sym_val(base, st);
                    if let SymVal::Seq {
                        ref mut scalar_arr,
                        ref mut field_arrs,
                        ..
                    } = seq
                    {
                        match new_val {
                            SymVal::Struct { fields, .. } => {
                                store_struct_fields(&fields, "", &it, field_arrs);
                            }
                            other => {
                                if let (Some(arr), Some(vt)) =
                                    (scalar_arr.take(), other.as_scalar().cloned())
                                {
                                    *scalar_arr = Some(Term::store(arr, it, vt));
                                }
                            }
                        }
                        self.assign_place(base, seq, st, span);
                    }
                }
            }
            _ => {}
        }
    }

    fn read_seq_elem(
        &self,
        elem_ty: &Ty,
        scalar_arr: Option<&Term>,
        field_arrs: &BTreeMap<String, Term>,
        idx: &Term,
        st: &mut SymState,
    ) -> SymVal {
        if let Ty::Struct { name, .. } = elem_ty {
            let sv = build_struct_from_field_arrs(self.pkg, name, "", field_arrs, idx);
            // Deep element invariant (§6.5): reading `frames.items[k].body` assumes `Span` invariant!
            self.assume_deep_struct_invariants(&sv, st);
            sv
        } else if let Some(arr) = scalar_arr {
            let val = Term::select(arr.clone(), idx.clone());
            self.assume_type_bounds(&val, elem_ty, &mut st.assumptions);
            SymVal::Scalar(val)
        } else {
            SymVal::Scalar(st.fresh_var("elem"))
        }
    }

    fn assume_deep_struct_invariants(&self, sv: &SymVal, st: &mut SymState) {
        if let SymVal::Struct { ty_name, fields } = sv {
            if let Some(s) = self.pkg.structs.get(ty_name) {
                for f in &s.fields {
                    if let Some(SymVal::Scalar(t)) = fields.get(&f.name) {
                        self.assume_type_bounds(t, &f.ty, &mut st.assumptions);
                    }
                }
            }
            self.assume_struct_invariant(ty_name, sv, st);
            for fv in fields.values() {
                self.assume_deep_struct_invariants(fv, st);
            }
        }
    }

    fn eval_sym_val(&mut self, expr: &Expr, st: &mut SymState) -> SymVal {
        match &expr.kind {
            ExprKind::Ident(id) => st
                .env
                .get(&id.name)
                .cloned()
                .unwrap_or_else(|| SymVal::Scalar(Term::var(id.name.clone()))),
            ExprKind::Field { base, field } => {
                let b = self.eval_sym_val(base, st);
                match b {
                    SymVal::Seq { len, .. } if field.name == "len" => SymVal::Scalar(len),
                    SymVal::Struct { mut fields, .. } => fields
                        .remove(&field.name)
                        .unwrap_or_else(|| SymVal::Scalar(st.fresh_var(&field.name))),
                    _ => SymVal::Scalar(st.fresh_var(&field.name)),
                }
            }
            ExprKind::Bracket { base, args } if args.len() == 1 => {
                let b = self.eval_sym_val(base, st);
                if let (
                    SymVal::Seq {
                        elem_ty,
                        scalar_arr,
                        field_arrs,
                        ..
                    },
                    IndexArg::Expr(ix),
                ) = (b, &args[0])
                {
                    let it = self.exec_scalar(ix, st);
                    self.read_seq_elem(&elem_ty, scalar_arr.as_ref(), &field_arrs, &it, st)
                } else {
                    SymVal::Scalar(st.fresh_var("idx"))
                }
            }
            _ => self.exec_expr(expr, st),
        }
    }

    fn exec_scalar(&mut self, expr: &Expr, st: &mut SymState) -> Term {
        self.exec_expr(expr, st)
            .as_scalar()
            .cloned()
            .unwrap_or_else(|| st.fresh_var("s"))
    }

    fn exec_cond_formula(&mut self, expr: &Expr, st: &mut SymState) -> Formula {
        match &expr.kind {
            ExprKind::Paren(e) => self.exec_cond_formula(e, st),
            ExprKind::Lit(Literal::Bool(b)) => Formula::Bool(*b),
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => Formula::not(self.exec_cond_formula(inner, st)),
            ExprKind::Binary { op, left, right } => match op {
                BinOp::And => {
                    let lf = self.exec_cond_formula(left, st);
                    let mut rst = st.clone();
                    rst.assumptions.push(lf.clone());
                    let rf = self.exec_cond_formula(right, &mut rst);
                    Formula::and(vec![lf, rf])
                }
                BinOp::Or => {
                    let lf = self.exec_cond_formula(left, st);
                    let mut rst = st.clone();
                    rst.assumptions.push(Formula::not(lf.clone()));
                    let rf = self.exec_cond_formula(right, &mut rst);
                    Formula::or(vec![lf, rf])
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let lt = self.exec_scalar(left, st);
                    let rt = self.exec_scalar(right, st);
                    match op {
                        BinOp::Eq => Formula::eq(lt, rt),
                        BinOp::Ne => Formula::ne(lt, rt),
                        BinOp::Lt => Formula::lt(lt, rt),
                        BinOp::Le => Formula::le(lt, rt),
                        BinOp::Gt => Formula::gt(lt, rt),
                        BinOp::Ge => Formula::ge(lt, rt),
                        _ => unreachable!(),
                    }
                }
                _ => Formula::ne(self.exec_scalar(expr, st), Term::c(0)),
            },
            _ => Formula::ne(self.exec_scalar(expr, st), Term::c(0)),
        }
    }

    fn eval_spec_formula(
        &self,
        expr: &Expr,
        st: &mut SymState,
        res: Option<&SymVal>,
        err: Option<&SymVal>,
        in_old: bool,
    ) -> Formula {
        match &expr.kind {
            ExprKind::Paren(e) => self.eval_spec_formula(e, st, res, err, in_old),
            ExprKind::Lit(Literal::Bool(b)) => Formula::Bool(*b),
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => Formula::not(self.eval_spec_formula(inner, st, res, err, in_old)),
            ExprKind::Binary { op, left, right } => match op {
                BinOp::And => Formula::and(vec![
                    self.eval_spec_formula(left, st, res, err, in_old),
                    self.eval_spec_formula(right, st, res, err, in_old),
                ]),
                BinOp::Or => Formula::or(vec![
                    self.eval_spec_formula(left, st, res, err, in_old),
                    self.eval_spec_formula(right, st, res, err, in_old),
                ]),
                BinOp::Imply => Formula::implies(
                    self.eval_spec_formula(left, st, res, err, in_old),
                    self.eval_spec_formula(right, st, res, err, in_old),
                ),
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let l = self.eval_spec_term(left, st, res, err, in_old);
                    let r = self.eval_spec_term(right, st, res, err, in_old);
                    match op {
                        BinOp::Eq => Formula::eq(l, r),
                        BinOp::Ne => Formula::ne(l, r),
                        BinOp::Lt => Formula::lt(l, r),
                        BinOp::Le => Formula::le(l, r),
                        BinOp::Gt => Formula::gt(l, r),
                        BinOp::Ge => Formula::ge(l, r),
                        _ => unreachable!(),
                    }
                }
                _ => Formula::Bool(true),
            },
            ExprKind::Quant {
                kind,
                var,
                range,
                body,
            } => {
                let lo = self.eval_spec_term(&range.lo, st, res, err, in_old);
                let hi_raw = self.eval_spec_term(&range.hi, st, res, err, in_old);
                let hi = if range.inclusive {
                    Term::add(hi_raw, Term::c(1))
                } else {
                    hi_raw
                };
                let mut qst = st.clone();
                qst.env
                    .insert(var.name.clone(), SymVal::Scalar(Term::var(var.name.clone())));
                qst.old_env
                    .insert(var.name.clone(), SymVal::Scalar(Term::var(var.name.clone())));
                let bf = self.eval_spec_formula(body, &mut qst, res, err, in_old);
                match kind {
                    QuantKind::Forall => Formula::Forall {
                        var: var.name.clone(),
                        lo,
                        hi,
                        body: Box::new(bf),
                    },
                    QuantKind::Exists => Formula::not(Formula::Forall {
                        var: var.name.clone(),
                        lo,
                        hi,
                        body: Box::new(Formula::not(bf)),
                    }),
                }
            }
            _ => Formula::ne(self.eval_spec_term(expr, st, res, err, in_old), Term::c(0)),
        }
    }

    fn eval_spec_term(
        &self,
        expr: &Expr,
        st: &mut SymState,
        res: Option<&SymVal>,
        err: Option<&SymVal>,
        in_old: bool,
    ) -> Term {
        self.eval_spec_val(expr, st, res, err, in_old)
            .as_scalar()
            .cloned()
            .unwrap_or_else(|| st.fresh_var("spec"))
    }

    fn eval_spec_val(
        &self,
        expr: &Expr,
        st: &mut SymState,
        res: Option<&SymVal>,
        err: Option<&SymVal>,
        in_old: bool,
    ) -> SymVal {
        let env = if in_old { &st.old_env } else { &st.env };
        match &expr.kind {
            ExprKind::Lit(Literal::Int(v, _)) => SymVal::Scalar(Term::c(*v as i128)),
            ExprKind::Lit(Literal::Bool(b)) => SymVal::Scalar(Term::c(i128::from(*b))),
            ExprKind::DotIdent(id) => SymVal::EnumTag(Term::c(self.tag_of(&id.name))),
            ExprKind::Ident(id) => {
                if id.name == "result" {
                    if let Some(r) = res {
                        return r.clone();
                    }
                }
                if id.name == "error" {
                    if let Some(e) = err {
                        return e.clone();
                    }
                }
                if let Some(v) = env.get(&id.name) {
                    return v.clone();
                }
                if let Some(v) = st.env.get(&id.name) {
                    return v.clone();
                }
                if let Some(c) = self.pkg.consts.get(&id.name) {
                    if let ConstVal::Int(n) = c.val {
                        return SymVal::Scalar(Term::c(n));
                    }
                }
                SymVal::Scalar(Term::var(id.name.clone()))
            }
            ExprKind::Paren(e) => self.eval_spec_val(e, st, res, err, in_old),
            ExprKind::Field { base, field } => {
                let b = self.eval_spec_val(base, st, res, err, in_old);
                match b {
                    SymVal::Seq { len, .. } if field.name == "len" => SymVal::Scalar(len),
                    SymVal::Struct { fields, .. } => fields
                        .get(&field.name)
                        .cloned()
                        .unwrap_or_else(|| SymVal::Scalar(Term::var(field.name.clone()))),
                    _ => SymVal::Scalar(Term::var(field.name.clone())),
                }
            }
            ExprKind::Bracket { base, args } if args.len() == 1 => {
                let b = self.eval_spec_val(base, st, res, err, in_old);
                if let (
                    SymVal::Seq {
                        elem_ty,
                        scalar_arr,
                        field_arrs,
                        ..
                    },
                    IndexArg::Expr(ix),
                ) = (b, &args[0])
                {
                    let it = self.eval_spec_term(ix, st, res, err, in_old);
                    if let Ty::Struct { name, .. } = elem_ty {
                        build_struct_from_field_arrs(self.pkg, &name, "", &field_arrs, &it)
                    } else if let Some(arr) = scalar_arr {
                        SymVal::Scalar(Term::select(arr, it))
                    } else {
                        SymVal::Scalar(Term::var("elem"))
                    }
                } else {
                    SymVal::Scalar(Term::var("idx"))
                }
            }
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: inner,
            } => SymVal::Scalar(Term::neg(self.eval_spec_term(inner, st, res, err, in_old))),
            ExprKind::Binary { op, left, right } => {
                let l = self.eval_spec_term(left, st, res, err, in_old);
                let r = self.eval_spec_term(right, st, res, err, in_old);
                match op {
                    BinOp::Add => SymVal::Scalar(Term::add(l, r)),
                    BinOp::Sub => SymVal::Scalar(Term::sub(l, r)),
                    BinOp::Mul => match (&l, &r) {
                        (Term::Const(a), _) => SymVal::Scalar(Term::mul_const(r, *a)),
                        (_, Term::Const(b)) => SymVal::Scalar(Term::mul_const(l, *b)),
                        _ => SymVal::Scalar(Term::Uninterp("mul".into(), vec![l, r])),
                    },
                    _ => SymVal::Scalar(Term::Uninterp(op.as_str().into(), vec![l, r])),
                }
            }
            ExprKind::Reduce {
                kind: ReduceKind::Sum,
                var,
                range,
                body,
            } => {
                let lo = self.eval_spec_term(&range.lo, st, res, err, in_old);
                let hi_raw = self.eval_spec_term(&range.hi, st, res, err, in_old);
                let hi = if range.inclusive {
                    Term::add(hi_raw, Term::c(1))
                } else {
                    hi_raw
                };
                // Extract the underlying array term `arr` when body is `arr[var]` or `arr[var].field`!
                if let Some(arr_term) =
                    self.extract_indexed_array_for_sum(body, &var.name, st, res, err, in_old)
                {
                    SymVal::Scalar(Term::sum(arr_term, lo, hi))
                } else {
                    SymVal::Scalar(Term::var("sum"))
                }
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(id) = &callee.kind {
                    if id.name == "old" && args.len() == 1 {
                        return self.eval_spec_val(&args[0].expr, st, res, err, true);
                    }
                    if prim_ty_from_name(&id.name).is_some() && args.len() == 1 {
                        return self.eval_spec_val(&args[0].expr, st, res, err, in_old);
                    }
                    // Inline ghost function (like `total(l)` in Ledger!).
                    if let Some(gf) = self.pkg.lookup_fn(&id.name) {
                        if let Some(body) = &gf.body {
                            if let Some(tail) = &body.tail {
                                let mut sub = st.clone();
                                for (p, a) in gf.params.iter().zip(args.iter()) {
                                    let av = self.eval_spec_val(&a.expr, st, res, err, in_old);
                                    sub.env.insert(p.name.clone(), av.clone());
                                    sub.old_env.insert(p.name.clone(), av);
                                }
                                return self.eval_spec_val(tail, &mut sub, None, None, false);
                            }
                        }
                    }
                }
                // Inline pure method in spec (like `self.at(k)` in RingBuf!).
                if let ExprKind::Field { base, field } = &callee.kind {
                    let recv = self.eval_spec_val(base, st, res, err, in_old);
                    if let SymVal::Struct { ref ty_name, .. } = recv {
                        if let Some(m) = self.pkg.lookup_method(ty_name, &field.name) {
                            if let Some(body) = &m.body {
                                let mut sub = st.clone();
                                sub.env.insert("self".into(), recv);
                                for (p, a) in m.params.iter().skip(1).zip(args.iter()) {
                                    let av = self.eval_spec_val(&a.expr, st, res, err, in_old);
                                    sub.env.insert(p.name.clone(), av);
                                }
                                if let Some(val) = self.eval_pure_body_as_sym(body, &mut sub) {
                                    return val;
                                }
                            }
                        }
                    }
                }
                SymVal::Scalar(Term::var("call_spec"))
            }
            _ => SymVal::Scalar(Term::var("spec_other")),
        }
    }

    fn extract_indexed_array_for_sum(
        &self,
        body: &Expr,
        bound_var: &str,
        st: &mut SymState,
        res: Option<&SymVal>,
        err: Option<&SymVal>,
        in_old: bool,
    ) -> Option<Term> {
        match &body.kind {
            // `arr[i].field` -> projected `field_arrs["field"]`!
            ExprKind::Field { base, field } => {
                if let ExprKind::Bracket {
                    base: arr_expr,
                    args,
                } = &base.kind
                {
                    if let Some(IndexArg::Expr(Expr {
                        kind: ExprKind::Ident(id),
                        ..
                    })) = args.first()
                    {
                        if id.name == bound_var {
                            let seq = self.eval_spec_val(arr_expr, st, res, err, in_old);
                            if let SymVal::Seq { field_arrs, .. } = seq {
                                return field_arrs.get(&field.name).cloned();
                            }
                        }
                    }
                }
                None
            }
            // `arr[i]` -> `scalar_arr`!
            ExprKind::Bracket {
                base: arr_expr,
                args,
            } => {
                if let Some(IndexArg::Expr(Expr {
                    kind: ExprKind::Ident(id),
                    ..
                })) = args.first()
                {
                    if id.name == bound_var {
                        let seq = self.eval_spec_val(arr_expr, st, res, err, in_old);
                        if let SymVal::Seq { scalar_arr, .. } = seq {
                            return scalar_arr;
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn check_vc(
        &mut self,
        code: &'static str,
        check_id: Option<bl_mir::CheckId>,
        span: Span,
        assumptions: &[Formula],
        goal: &Formula,
        msg: impl Into<String>,
        hint: Option<&str>,
    ) {
        self.cert.total_vcs += 1;
        match prove(assumptions, goal) {
            ProofResult::Proved => {
                self.cert.proved_vcs += 1;
                if let Some(cid) = check_id {
                    self.cert.certified_checks.insert(cid);
                }
            }
            ProofResult::Counterexample(model) => {
                self.failed += 1;
                let mut d = Diagnostic::new(code, span, msg);
                d.fn_name = Some(self.func.key.clone());
                for (k, v) in filter_user_model(&model) {
                    d.cex.insert(k, CexVal::Scalar(v.to_string()));
                }
                if let Some(h) = hint {
                    d.fixes.push(FixHint::new("hint", h));
                }
                self.diags.push(d);
            }
            ProofResult::Unknown(reason) => {
                self.unproved += 1;
                self.diags.push(Diagnostic::new(
                    code,
                    span,
                    format!("{} (unproved: {reason})", msg.into()),
                ));
            }
        }
    }

    fn merge_states(&self, out: &mut SymState, cond: &Formula, t: &SymState, e: &SymState) {
        for (k, tv) in &t.env {
            if let Some(ev) = e.env.get(k) {
                if let (Some(a), Some(b)) = (tv.as_scalar(), ev.as_scalar()) {
                    if a != b {
                        out.env.insert(
                            k.clone(),
                            SymVal::Scalar(Term::Ite(
                                Box::new(cond.clone()),
                                Box::new(a.clone()),
                                Box::new(b.clone()),
                            )),
                        );
                    }
                }
            }
        }
    }

fn merge_sym_val(cond: &Formula, a: &SymVal, b: &SymVal) -> SymVal {
    if a == b {
        return a.clone();
    }
    match (a, b) {
        (SymVal::Scalar(ta), SymVal::Scalar(tb)) => SymVal::Scalar(Term::Ite(
            Box::new(cond.clone()),
            Box::new(ta.clone()),
            Box::new(tb.clone()),
        )),
        (
            SymVal::Struct {
                ty_name,
                fields: fa,
            },
            SymVal::Struct { fields: fb, .. },
        ) => {
            let mut merged = BTreeMap::new();
            for (k, va) in fa {
                if let Some(vb) = fb.get(k) {
                    merged.insert(k.clone(), Self::merge_sym_val(cond, va, vb));
                } else {
                    merged.insert(k.clone(), va.clone());
                }
            }
            SymVal::Struct {
                ty_name: ty_name.clone(),
                fields: merged,
            }
        }
        _ => a.clone(),
    }
}

    fn bind_sym_pattern(&self, pat: &Pattern, val: SymVal, ty: &Ty, st: &mut SymState) {
        if let Some(atom) = pat.atoms.first() {
            match atom {
                PatAtom::Path { path, .. } => {
                    if let Some(id) = path.as_single() {
                        st.env.insert(id.name.clone(), val);
                        st.types.insert(id.name.clone(), ty.clone());
                    }
                }
                PatAtom::Struct { fields, .. } => {
                    if let SymVal::Struct {
                        ty_name,
                        fields: map,
                    } = val
                    {
                        let sinfo = self.pkg.structs.get(&ty_name);
                        for fp in fields {
                            if let Some(fv) = map.get(&fp.name.name).cloned() {
                                let fty = sinfo
                                    .and_then(|s| s.fields.iter().find(|f| f.name == fp.name.name))
                                    .map(|f| f.ty.clone())
                                    .unwrap_or(Ty::Unknown);
                                if let Some(sub) = &fp.pat {
                                    self.bind_sym_pattern(sub, fv, &fty, st);
                                } else {
                                    st.env.insert(fp.name.name.clone(), fv);
                                    st.types.insert(fp.name.name.clone(), fty);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn infer_expr_ty(&self, expr: &Expr, st: &SymState) -> Ty {
        match &expr.kind {
            ExprKind::Ident(id) => st
                .types
                .get(&id.name)
                .cloned()
                .or_else(|| self.pkg.consts.get(&id.name).map(|c| c.ty.clone()))
                .unwrap_or(Ty::Usize),
            ExprKind::Paren(e) => self.infer_expr_ty(e, st),
            ExprKind::Field { base, field } => {
                let bt = self.infer_expr_ty(base, st);
                match bt.unrefine() {
                    Ty::Slice(_) | Ty::Array { .. } | Ty::Str if field.name == "len" => Ty::Usize,
                    Ty::Struct { name, targs, .. } => {
                        if let Some(s) = self.pkg.structs.get(name) {
                            let (tm, cm) = build_subst_maps(&s.tparams, targs);
                            if let Some(f) = s.fields.iter().find(|f| f.name == field.name) {
                                return f.ty.subst(&tm, &cm);
                            }
                        }
                        Ty::Unknown
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Bracket { base, args } => {
                let bt = self.infer_expr_ty(base, st);
                match (bt.unrefine(), args.first()) {
                    (Ty::Array { elem, .. } | Ty::Slice(elem), Some(IndexArg::Expr(_))) => {
                        elem.as_ref().clone()
                    }
                    (Ty::Array { elem, .. } | Ty::Slice(elem), Some(IndexArg::Range { .. })) => {
                        Ty::Slice(elem.clone())
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Binary { left, right, .. } => {
                let lt = self.infer_expr_ty(left, st);
                if lt != Ty::Unknown && lt != Ty::IntLit {
                    lt.unrefine().clone()
                } else {
                    self.infer_expr_ty(right, st).unrefine().clone()
                }
            }
            ExprKind::Call { callee, .. } => {
                if let ExprKind::Ident(id) = &callee.kind {
                    if let Some(p) = prim_ty_from_name(&id.name) {
                        return p;
                    }
                    if let Some(f) = self.pkg.lookup_fn(&id.name) {
                        return f.ret.ty.clone();
                    }
                }
                if let ExprKind::Field { base, field } = &callee.kind {
                    if let Some(sname) = self.expr_struct_name(base, st) {
                        if let Some(m) = self.pkg.lookup_method(&sname, &field.name) {
                            return m.ret.ty.clone();
                        }
                    }
                }
                Ty::Unknown
            }
            ExprKind::Unary {
                op: UnaryOp::Try,
                expr: inner,
            } => match self.infer_expr_ty(inner, st) {
                Ty::ErrorUnion { ok, .. } => *ok,
                other => other,
            },
            ExprKind::StructLit { head, .. } => {
                if let ExprKind::Ident(id) = &head.kind {
                    let name = if id.name == "Self" {
                        self.func.owner_type.clone().unwrap_or_default()
                    } else {
                        id.name.clone()
                    };
                    if let Some(s) = self.pkg.structs.get(&name) {
                        return Ty::Struct {
                            name: s.name.clone(),
                            targs: Vec::new(),
                            kind: s.kind,
                        };
                    }
                }
                Ty::Unknown
            }
            ExprKind::ArrayRepeat { elem, .. } => Ty::Array {
                elem: Box::new(self.infer_expr_ty(elem, st)),
                len: ConstVal::Int(0),
            },
            ExprKind::Lit(Literal::Int(_, _)) => Ty::IntLit,
            _ => Ty::Unknown,
        }
    }

    fn expr_struct_name(&self, expr: &Expr, st: &SymState) -> Option<String> {
        if let Ty::Struct { name, .. } = self.infer_expr_ty(expr, st) {
            return Some(name);
        }
        if let ExprKind::Ident(id) = &expr.kind {
            if let Some(SymVal::Struct { ty_name, .. }) = st.env.get(&id.name) {
                return Some(ty_name.clone());
            }
        }
        None
    }

    fn self_ty(&self) -> Option<&Ty> {
        self.func
            .params
            .first()
            .filter(|p| p.name == "self")
            .map(|p| &p.ty)
    }

    fn tparam_names(&self) -> BTreeSet<String> {
        self.func
            .owner_tparams
            .iter()
            .chain(self.func.tparams.iter())
            .map(|p| p.name.clone())
            .collect()
    }
}

enum ExecFlow {
    Normal(Option<SymVal>),
    Diverged,
}

fn sym_val_equals(a: &SymVal, b: &SymVal) -> Formula {
    match (a, b) {
        (SymVal::Scalar(t1), SymVal::Scalar(t2)) | (SymVal::EnumTag(t1), SymVal::EnumTag(t2)) => {
            Formula::eq(t1.clone(), t2.clone())
        }
        (SymVal::Struct { fields: f1, .. }, SymVal::Struct { fields: f2, .. }) => {
            let mut eqs = Vec::new();
            for (k, v1) in f1 {
                if let Some(v2) = f2.get(k) {
                    eqs.push(sym_val_equals(v1, v2));
                }
            }
            Formula::and(eqs)
        }
        (
            SymVal::Seq {
                len: l1,
                scalar_arr: s1,
                field_arrs: fa1,
                ..
            },
            SymVal::Seq {
                len: l2,
                scalar_arr: s2,
                field_arrs: fa2,
                ..
            },
        ) => {
            let mut eqs = vec![Formula::eq(l1.clone(), l2.clone())];
            if let (Some(a1), Some(a2)) = (s1, s2) {
                eqs.push(Formula::eq(a1.clone(), a2.clone()));
            }
            for (k, a1) in fa1 {
                if let Some(a2) = fa2.get(k) {
                    eqs.push(Formula::eq(a1.clone(), a2.clone()));
                }
            }
            Formula::and(eqs)
        }
        _ => Formula::Bool(true),
    }
}

fn flatten_struct_repeat(
    fields: &BTreeMap<String, SymVal>,
    prefix: &str,
    len: &Term,
    out: &mut BTreeMap<String, Term>,
) {
    for (k, v) in fields {
        let path = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            SymVal::Struct { fields: sub, .. } => flatten_struct_repeat(sub, &path, len, out),
            other => {
                let vt = other.as_scalar().cloned().unwrap_or(Term::c(0));
                out.insert(path, Term::repeat(vt, len.clone()));
            }
        }
    }
}

fn store_struct_fields(
    fields: &BTreeMap<String, SymVal>,
    prefix: &str,
    idx: &Term,
    arrs: &mut BTreeMap<String, Term>,
) {
    for (k, v) in fields {
        let path = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            SymVal::Struct { fields: sub, .. } => store_struct_fields(sub, &path, idx, arrs),
            other => {
                if let (Some(arr), Some(vt)) = (arrs.get(&path).cloned(), other.as_scalar().cloned())
                {
                    arrs.insert(path, Term::store(arr, idx.clone(), vt));
                }
            }
        }
    }
}

fn build_struct_from_field_arrs(
    pkg: &Package,
    struct_name: &str,
    prefix: &str,
    arrs: &BTreeMap<String, Term>,
    idx: &Term,
) -> SymVal {
    let mut fields = BTreeMap::new();
    if let Some(s) = pkg.structs.get(struct_name) {
        for f in &s.fields {
            let path = if prefix.is_empty() {
                f.name.clone()
            } else {
                format!("{prefix}.{}", f.name)
            };
            if let Ty::Struct { name: sub_name, .. } = &f.ty {
                fields.insert(
                    f.name.clone(),
                    build_struct_from_field_arrs(pkg, sub_name, &path, arrs, idx),
                );
            } else if let Some(arr) = arrs.get(&path) {
                fields.insert(f.name.clone(), SymVal::Scalar(Term::select(arr.clone(), idx.clone())));
            } else {
                fields.insert(f.name.clone(), SymVal::Scalar(Term::var(path)));
            }
        }
    }
    SymVal::Struct {
        ty_name: struct_name.to_string(),
        fields,
    }
}

fn collect_modified_roots(block: &Block) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for st in &block.stmts {
        match st {
            Stmt::Assign { target, .. } => {
                if let Some(r) = root_of_expr(target) {
                    out.insert(r);
                }
            }
            Stmt::If {
                then_block,
                else_branch,
                ..
            } => {
                out.extend(collect_modified_roots(then_block));
                if let Some(StmtElse::Block(b)) = else_branch {
                    out.extend(collect_modified_roots(b));
                }
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                out.extend(collect_modified_roots(body));
            }
            _ => {}
        }
    }
    out
}

fn collect_modified_field_paths(block: &Block) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for st in &block.stmts {
        if let Stmt::Assign { target, .. } = st {
            // `accounts[i].id = ...` -> (`accounts`, Some(`id`))!
            if let ExprKind::Field { base, field } = &target.kind {
                if let ExprKind::Bracket { base: arr, .. } = &base.kind {
                    if let Some(r) = root_of_expr(arr) {
                        out.push((r, Some(field.name.clone())));
                        continue;
                    }
                }
            }
            if let Some(r) = root_of_expr(target) {
                out.push((r, None));
            }
        }
    }
    out
}

fn root_of_expr(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Ident(id) => Some(id.name.clone()),
        ExprKind::Field { base, .. } | ExprKind::Bracket { base, .. } => root_of_expr(base),
        _ => None,
    }
}

fn unwrap_paren(expr: &Expr) -> &Expr {
    match &expr.kind {
        ExprKind::Paren(e) => unwrap_paren(e),
        _ => expr,
    }
}

fn prim_ty_from_name(name: &str) -> Option<Ty> {
    Some(match name {
        "u8" => Ty::U8,
        "u16" => Ty::U16,
        "u32" => Ty::U32,
        "u64" => Ty::U64,
        "usize" => Ty::Usize,
        "i8" => Ty::I8,
        "i16" => Ty::I16,
        "i32" => Ty::I32,
        "i64" => Ty::I64,
        _ => return None,
    })
}
