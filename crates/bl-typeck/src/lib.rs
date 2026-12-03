use bl_ast::*;
use bl_diag::{DiagBag, Diagnostic, Span};
use bl_hir::*;
use std::collections::{BTreeMap, BTreeSet};

/// Output summary produced by Tier-0 static checking (zero SMT).
#[derive(Debug, Clone, Default)]
pub struct CheckSummary {
    pub may_call_witness: BTreeSet<String>,
    pub call_graph: BTreeMap<String, BTreeSet<String>>,
    pub stack_frame_bytes: BTreeMap<String, usize>,
    pub expect_sites: Vec<ExpectSite>,
    pub trusted_items: Vec<(String, Span)>,
}

#[derive(Debug, Clone)]
pub struct ExpectSite {
    pub fn_name: String,
    pub reason: String,
    pub span: Span,
}

/// Run the full solver-free Tier-0 frontend check (§6.6, §8.1).
pub fn check_package(pkg: &Package, diags: &mut DiagBag) -> CheckSummary {
    let mut summary = CheckSummary::default();

    // 1. Check struct derives (no floats in @derive(Eq, Ord, Hash)), layouts (T070), views (O010),
    //    and O003 (`pub fn` returning `-> inout ... from self` on struct with invariant).
    check_structs_and_types(pkg, &mut summary, diags);

    // 2. Check comptime asserts (§4.7).
    for ca in &pkg.comptime_asserts {
        let mut eval = ComptimeEval::new(pkg);
        match eval.eval_expr(&ca.expr) {
            Ok(ConstVal::Bool(true)) => {}
            Ok(ConstVal::Bool(false)) => {
                diags.push(Diagnostic::new(
                    "C010",
                    ca.span,
                    "comptime assert evaluated to false",
                ));
            }
            Ok(_) => {
                diags.push(Diagnostic::new(
                    "T001",
                    ca.span,
                    "comptime assert condition must be bool",
                ));
            }
            Err(d) => diags.push(d),
        }
    }

    // 3. Check every function body (types, literals, modes, exclusivity, linearity, ghost, loops, calls).
    for func in &pkg.funcs {
        if func.is_trusted {
            summary.trusted_items.push((func.key.clone(), func.span));
        }
        check_function(pkg, func, &mut summary, diags);
    }

    // 4. Check executable call graph acyclicity & transitive `may_call_witness` ban (K020, §4.6).
    check_call_graph_and_witness(pkg, &mut summary, diags);

    diags.sort_deterministic();
    summary
}

fn check_structs_and_types(pkg: &Package, summary: &mut CheckSummary, diags: &mut DiagBag) {
    // Refinement definedness (T060) & float ban in `where` (T090).
    for t in pkg.types.values() {
        if let Some(ref_expr) = &t.refinement {
            check_refinement_definedness(pkg, ref_expr, &t.base_ty, diags);
            if expr_mentions_float(ref_expr) {
                diags.push(Diagnostic::new(
                    "T090",
                    ref_expr.span,
                    "floating-point values are forbidden in refinement 'where' clauses",
                ));
            }
        }
        for tp in &t.tparams {
            if tp.is_ghost_index && tp.const_ty.as_ref().is_some_and(Ty::is_float) {
                diags.push(Diagnostic::new(
                    "T090",
                    tp.span,
                    format!(
                        "ghost index parameter '{}' of '{}' cannot have floating-point type",
                        tp.name, t.name
                    ),
                ));
            }
        }
    }

    // Struct checks: derives, view containment, stack size (T070).
    for s in pkg.structs.values() {
        if s.is_trusted {
            summary.trusted_items.push((s.name.clone(), s.span));
        }
        let has_float = s.fields.iter().any(|f| !f.is_ghost && f.ty.is_float());
        if has_float
            && s.derives
                .iter()
                .any(|d| matches!(d.as_str(), "Eq" | "Ord" | "Hash"))
        {
            diags.push(Diagnostic::new(
                "T090",
                s.span,
                format!(
                    "@derive(Eq/Ord/Hash) is forbidden on struct '{}' containing float fields",
                    s.name
                ),
            ));
        }
        // O010: non-view structs may not store a view struct or slice field.
        if s.kind != StructKind::View {
            for f in &s.fields {
                if !f.is_ghost && f.ty.is_view() {
                    diags.push(Diagnostic::new(
                        "O010",
                        f.span,
                        format!(
                            "view type '{}' cannot be stored in non-view struct '{}'",
                            f.ty.display(),
                            s.name
                        ),
                    ));
                }
            }
        }
        // T070: concrete struct size <= 64 KiB.
        if s.tparams.is_empty() {
            let sty = Ty::Struct {
                name: s.name.clone(),
                targs: Vec::new(),
                kind: s.kind,
            };
            if let Some((sz, _)) = pkg.layout_of(&sty) {
                if sz > VALUE_STACK_MAX_BYTES {
                    diags.push(Diagnostic::new(
                        "T070",
                        s.span,
                        format!(
                            "by-value struct '{}' size ({sz} B) exceeds value_stack_max ({VALUE_STACK_MAX_BYTES} B)",
                            s.name
                        ),
                    ));
                }
            }
        }
        for inv in &s.invariants {
            if expr_mentions_float(inv) {
                diags.push(Diagnostic::new(
                    "T090",
                    inv.span,
                    "floating-point values are forbidden in struct invariants",
                ));
            }
        }
        for tp in &s.tparams {
            if tp.is_ghost_index && tp.const_ty.as_ref().is_some_and(Ty::is_float) {
                diags.push(Diagnostic::new(
                    "T090",
                    tp.span,
                    format!(
                        "ghost index parameter '{}' of struct '{}' cannot have floating-point type",
                        tp.name, s.name
                    ),
                ));
            }
        }
        // R83 Σ-type dependent field telescope check (T060 / T061 / T090).
        let mut tparam_vals: BTreeSet<String> = s
            .tparams
            .iter()
            .filter(|tp| tp.is_const || tp.is_ghost_index)
            .map(|tp| tp.name.clone())
            .collect();
        tparam_vals.extend(pkg.consts.keys().cloned());
        let mut prior_fields: BTreeSet<String> = BTreeSet::new();
        for f in &s.fields {
            if let Some(ty_ast) = &f.ty_ast {
                check_type_expr_dep_scope(
                    pkg,
                    ty_ast,
                    &prior_fields,
                    &tparam_vals,
                    true,
                    &format!("field '{}'", f.name),
                    diags,
                );
            }
            if let Some(w) = &f.where_clause {
                check_refinement_definedness(pkg, w, &f.ty, diags);
                if expr_mentions_float(w) {
                    diags.push(Diagnostic::new(
                        "T090",
                        w.span,
                        format!(
                            "floating-point values are forbidden in field '{}' where clause",
                            f.name
                        ),
                    ));
                }
                let mut allowed = prior_fields.clone();
                allowed.insert(f.name.clone());
                check_dep_expr_scope(
                    w,
                    &allowed,
                    &tparam_vals,
                    true,
                    &format!("field '{}' where clause", f.name),
                    diags,
                );
            }
            prior_fields.insert(f.name.clone());
        }
    }
}

/// Solver-free definedness check for `type R = T where P` (§4.4, T060).
fn check_refinement_definedness(
    _pkg: &Package,
    expr: &Expr,
    _base_ty: &Ty,
    diags: &mut DiagBag,
) {
    let mut nonzero_guards: BTreeSet<String> = BTreeSet::new();
    check_defined_expr(expr, &mut nonzero_guards, diags);
}

fn check_defined_expr(expr: &Expr, nonzero_guards: &mut BTreeSet<String>, diags: &mut DiagBag) {
    match &expr.kind {
        ExprKind::Paren(e) => check_defined_expr(e, nonzero_guards, diags),
        ExprKind::Binary {
            op: BinOp::And,
            left,
            right,
        } => {
            check_defined_expr(left, nonzero_guards, diags);
            let mut right_guards = nonzero_guards.clone();
            collect_nonzero_guard(left, &mut right_guards);
            check_defined_expr(right, &mut right_guards, diags);
        }
        ExprKind::Binary {
            op: BinOp::Div | BinOp::Rem,
            left,
            right,
        } => {
            check_defined_expr(left, nonzero_guards, diags);
            check_defined_expr(right, nonzero_guards, diags);
            let guarded = match &right.kind {
                ExprKind::Lit(Literal::Int(v, _)) => *v != 0,
                ExprKind::Ident(id) => nonzero_guards.contains(&id.name),
                _ => false,
            };
            if !guarded {
                diags.push(Diagnostic::new(
                    "T060",
                    expr.span,
                    "refinement predicate contains unguarded division/remainder (must guard divisor != 0)",
                ));
            }
        }
        ExprKind::Binary { left, right, .. } => {
            check_defined_expr(left, nonzero_guards, diags);
            check_defined_expr(right, nonzero_guards, diags);
        }
        ExprKind::Unary { expr: inner, .. } => check_defined_expr(inner, nonzero_guards, diags),
        _ => {}
    }
}

fn collect_nonzero_guard(expr: &Expr, out: &mut BTreeSet<String>) {
    match &expr.kind {
        ExprKind::Paren(e) => collect_nonzero_guard(e, out),
        ExprKind::Binary {
            op: BinOp::And,
            left,
            right,
        } => {
            collect_nonzero_guard(left, out);
            collect_nonzero_guard(right, out);
        }
        ExprKind::Binary {
            op: BinOp::Ne | BinOp::Gt | BinOp::Lt,
            left,
            right,
        } => {
            if let (ExprKind::Ident(id), ExprKind::Lit(Literal::Int(0, _))) =
                (&left.kind, &right.kind)
            {
                out.insert(id.name.clone());
            } else if let (ExprKind::Lit(Literal::Int(0, _)), ExprKind::Ident(id)) =
                (&left.kind, &right.kind)
            {
                out.insert(id.name.clone());
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinState {
    NonLinear,
    Owned,
    Moved,
    Reserved,
    ErrReserved,
    ErrReservedConsumedOnSuccess,
    BorrowedIn,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct LocalVar {
    ty: Ty,
    mutable: bool,
    is_ghost: bool,
    mode: Mode,
    lin: LinState,
    /// Borrow origin root if this local holds a `from` borrowed result.
    borrow_root: Option<String>,
    decl_span: Span,
}

struct FnChecker<'a> {
    pkg: &'a Package,
    func: &'a FnInfo,
    summary: &'a mut CheckSummary,
    diags: &'a mut DiagBag,
    vars: BTreeMap<String, LocalVar>,
    scope_stack: Vec<Vec<String>>,
    /// Frozen roots (during `for`, `with`, or active `from` borrows).
    frozen_roots: BTreeSet<String>,
    /// Seized capability paths (during `with cap` or `scope cap`).
    seized_caps: Vec<String>,
    tparams: BTreeSet<String>,
    type_param_bounds: BTreeMap<String, Vec<String>>,
    const_param_types: BTreeMap<String, Ty>,
    ghost_index_params: BTreeMap<String, Ty>,
    frame_bytes: usize,
    in_spec: bool,
    in_defer: bool,
}

fn check_function(
    pkg: &Package,
    func: &FnInfo,
    summary: &mut CheckSummary,
    diags: &mut DiagBag,
) {
    // O003: `pub fn` returning `-> inout ... from self` is forbidden on a struct with an invariant.
    if func.is_pub && func.ret.mode == RetMode::Inout {
        if let Some(owner) = &func.owner_type {
            if pkg
                .structs
                .get(owner)
                .is_some_and(|s| !s.invariants.is_empty())
            {
                diags.push(Diagnostic::new(
                    "O003",
                    func.ret.span,
                    format!(
                        "pub fn '{}.{}' cannot return '-> inout' on struct '{}' which declares an invariant",
                        owner, func.name, owner
                    ),
                ));
            }
        }
    }

    // O010: returning a view struct or slice without `from` is forbidden.
    if func.ret.ty.is_view()
        && func.ret.origin.is_none()
        && func.ret.ty != Ty::Str
        && func.kind != FnKind::Ghost
    {
        diags.push(Diagnostic::new(
            "O010",
            func.ret.span,
            format!(
                "view return type '{}' requires a 'from <param>' origin",
                func.ret.ty.display()
            ),
        ));
    }

    // Check clauses for floats (T090).
    for c in &func.clauses {
        if expr_mentions_float(&c.expr) {
            diags.push(Diagnostic::new(
                "T090",
                c.span,
                "floating-point values are forbidden in specification clauses",
            ));
        }
    }

    let mut tparams = BTreeSet::new();
    let mut type_param_bounds = BTreeMap::new();
    let mut const_param_types = BTreeMap::new();
    let mut ghost_index_params = BTreeMap::new();
    for tp in func.owner_tparams.iter().chain(func.tparams.iter()) {
        tparams.insert(tp.name.clone());
        if tp.is_const {
            if let Some(ct) = &tp.const_ty {
                const_param_types.insert(tp.name.clone(), ct.clone());
            }
        } else if tp.is_ghost_index {
            if tp.const_ty.as_ref().is_some_and(Ty::is_float) {
                diags.push(Diagnostic::new(
                    "T090",
                    tp.span,
                    format!(
                        "ghost index parameter '{}' of '{}' cannot have floating-point type",
                        tp.name, func.key
                    ),
                ));
            }
            let gt = tp.const_ty.clone().unwrap_or(Ty::Usize);
            ghost_index_params.insert(tp.name.clone(), gt);
        } else {
            type_param_bounds.insert(tp.name.clone(), tp.bounds.clone());
        }
    }

    // R83 Π-type dependent parameter & return telescope check (T060 / T061 / T090).
    let mut val_tparams: BTreeSet<String> = const_param_types
        .keys()
        .chain(ghost_index_params.keys())
        .chain(pkg.consts.keys())
        .cloned()
        .collect();
    if func.owner_type.is_some() {
        val_tparams.insert("self".into());
    }
    let mut prior_params: BTreeSet<String> = BTreeSet::new();
    for p in &func.params {
        if let Some(ty_ast) = &p.ty_ast {
            check_type_expr_dep_scope(
                pkg,
                ty_ast,
                &prior_params,
                &val_tparams,
                false,
                &format!("parameter '{}'", p.name),
                diags,
            );
        }
        if let Some(w) = &p.where_clause {
            check_refinement_definedness(pkg, w, &p.ty, diags);
            if expr_mentions_float(w) {
                diags.push(Diagnostic::new(
                    "T090",
                    w.span,
                    format!(
                        "floating-point values are forbidden in parameter '{}' where clause",
                        p.name
                    ),
                ));
            }
            let mut allowed = prior_params.clone();
            allowed.insert(p.name.clone());
            check_dep_expr_scope(
                w,
                &allowed,
                &val_tparams,
                false,
                &format!("parameter '{}' where clause", p.name),
                diags,
            );
        }
        prior_params.insert(p.name.clone());
    }
    if let Some(ret_ast) = &func.ret.ty_ast {
        check_type_expr_dep_scope(
            pkg,
            ret_ast,
            &prior_params,
            &val_tparams,
            false,
            &format!("return type of '{}'", func.key),
            diags,
        );
    }
    if let Some(w) = &func.ret.where_clause {
        check_refinement_definedness(pkg, w, &func.ret.ty, diags);
        if expr_mentions_float(w) {
            diags.push(Diagnostic::new(
                "T090",
                w.span,
                format!(
                    "floating-point values are forbidden in return where clause of '{}'",
                    func.key
                ),
            ));
        }
        let mut allowed = prior_params.clone();
        allowed.insert("result".into());
        if let Some(b) = &func.ret.binder {
            allowed.insert(b.clone());
        }
        check_dep_expr_scope(
            w,
            &allowed,
            &val_tparams,
            false,
            &format!("return where clause of '{}'", func.key),
            diags,
        );
    }

    let mut vars = BTreeMap::new();
    let mut frame_bytes = 0usize;
    for p in &func.params {
        // O010: view cannot be passed by `take`.
        if p.mode == Mode::Take && p.ty.is_view() {
            diags.push(Diagnostic::new(
                "O010",
                p.span,
                format!("view type '{}' cannot be passed by 'take'", p.ty.display()),
            ));
        }
        // T070: parameter size <= 64 KiB.
        if let Some((sz, _)) = pkg.layout_of(&p.ty) {
            if sz > VALUE_STACK_MAX_BYTES {
                diags.push(Diagnostic::new(
                    "T070",
                    p.span,
                    format!(
                        "parameter '{}' size ({sz} B) exceeds value_stack_max ({VALUE_STACK_MAX_BYTES} B)",
                        p.name
                    ),
                ));
            }
            frame_bytes = frame_bytes.saturating_add(sz);
        }
        let lin = if p.ty.is_linear() {
            match p.mode {
                Mode::Take => LinState::Owned,
                Mode::In | Mode::Inout => LinState::BorrowedIn,
                Mode::Cap => LinState::NonLinear,
            }
        } else {
            LinState::NonLinear
        };
        vars.insert(
            p.name.clone(),
            LocalVar {
                ty: p.ty.clone(),
                mutable: p.mode == Mode::Inout,
                is_ghost: func.kind == FnKind::Ghost,
                mode: p.mode,
                lin,
                borrow_root: None,
                decl_span: p.span,
            },
        );
    }

    let mut fc = FnChecker {
        pkg,
        func,
        summary,
        diags,
        vars,
        scope_stack: vec![Vec::new()],
        frozen_roots: BTreeSet::new(),
        seized_caps: Vec::new(),
        tparams,
        type_param_bounds,
        const_param_types,
        ghost_index_params,
        frame_bytes,
        in_spec: func.kind == FnKind::Ghost,
        in_defer: false,
    };

    // Type-check clauses in spec mode.
    let saved_spec = fc.in_spec;
    fc.in_spec = true;
    for c in &func.clauses {
        let _ = fc.check_expr(&c.expr, Some(&Ty::Bool));
    }
    for p in &func.params {
        if let Some(w) = &p.where_clause {
            let _ = fc.check_expr(w, Some(&Ty::Bool));
        }
    }
    if let Some(w) = &func.ret.where_clause {
        let ret_ok = match &func.ret.ty {
            Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
            other => other.clone(),
        };
        let binder_name = func.ret.binder.clone();
        if let Some(ref b) = binder_name {
            fc.vars.insert(
                b.clone(),
                LocalVar {
                    ty: ret_ok,
                    mutable: false,
                    is_ghost: true,
                    mode: Mode::In,
                    lin: LinState::NonLinear,
                    borrow_root: None,
                    decl_span: func.ret.span,
                },
            );
        }
        let _ = fc.check_expr(w, Some(&Ty::Bool));
        if let Some(ref b) = binder_name {
            fc.vars.remove(b);
        }
    }
    fc.in_spec = saved_spec;

    if let Some(body) = &func.body {
        let expected_ok = match &func.ret.ty {
            Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
            other => other.clone(),
        };
        let body_ty = fc.check_block(body, Some(&expected_ok));
        if expected_ok != Ty::Void
            && body_ty != Ty::Never
            && body_ty != Ty::Unknown
            && !types_compatible_read(pkg, &body_ty, &expected_ok)
        {
            fc.diags.push(Diagnostic::new(
                "T001",
                body.span,
                format!(
                    "function '{}' returns '{}', expected '{}'",
                    func.key,
                    body_ty.display(),
                    expected_ok.display()
                ),
            ));
        }

        // Check all linear bindings were consumed before ordinary exit (K030).
        fc.check_linear_exit(false, body.span);
    }

    fc.summary
        .stack_frame_bytes
        .insert(func.key.clone(), fc.frame_bytes);
}

impl<'a> FnChecker<'a> {
    fn push_scope(&mut self) {
        self.scope_stack.push(Vec::new());
    }

    fn pop_scope(&mut self, end_span: Span) {
        if let Some(names) = self.scope_stack.pop() {
            for name in names {
                if let Some(v) = self.vars.remove(&name) {
                    if matches!(v.lin, LinState::Owned | LinState::ErrReserved) {
                        self.diags.push(Diagnostic::new(
                            "K030",
                            end_span,
                            format!(
                                "linear value '{}' is not consumed before leaving scope",
                                name
                            ),
                        ));
                    }
                }
            }
        }
    }

    fn declare_var(&mut self, name: &Ident, info: LocalVar) {
        // R031: no shadowing in BiggerLang.
        if self.vars.contains_key(&name.name) || self.pkg.consts.contains_key(&name.name) {
            self.diags.push(Diagnostic::new(
                "R031",
                name.span,
                format!("shadowing '{}' is forbidden", name.name),
            ));
        }
        if let Some((sz, _)) = self.pkg.layout_of(&info.ty) {
            if sz > VALUE_STACK_MAX_BYTES && !info.is_ghost {
                self.diags.push(Diagnostic::new(
                    "T070",
                    name.span,
                    format!(
                        "local '{}' size ({sz} B) exceeds value_stack_max ({VALUE_STACK_MAX_BYTES} B); use alloc.make",
                        name.name
                    ),
                ));
            }
            self.frame_bytes = self.frame_bytes.saturating_add(sz);
        }
        self.vars.insert(name.name.clone(), info);
        if let Some(top) = self.scope_stack.last_mut() {
            top.push(name.name.clone());
        }
    }

    fn check_linear_exit(&mut self, is_err_exit: bool, span: Span) {
        for (name, v) in &self.vars {
            match (is_err_exit, v.lin) {
                (false, LinState::Owned | LinState::ErrReserved) => {
                    self.diags.push(Diagnostic::new(
                        "K030",
                        span,
                        format!("linear value '{}' must be consumed before returning", name),
                    ));
                }
                (true, LinState::Owned) => {
                    self.diags.push(Diagnostic::new(
                        "K030",
                        span,
                        format!(
                            "linear value '{}' is not consumed on failure exit (add defer/errdefer)",
                            name
                        ),
                    ));
                }
                (true, LinState::ErrReservedConsumedOnSuccess) => {
                    self.diags.push(Diagnostic::new(
                        "K032",
                        span,
                        format!(
                            "failure exit reachable after explicit consumption of errdefer-reserved linear value '{}'",
                            name
                        ),
                    ));
                }
                _ => {}
            }
        }
    }

    fn check_block(&mut self, block: &Block, expected: Option<&Ty>) -> Ty {
        self.push_scope();
        let mut diverged = false;
        let last_idx = block.stmts.len().saturating_sub(1);
        for (idx, st) in block.stmts.iter().enumerate() {
            let is_last = idx == last_idx && block.tail.is_none();
            let st_ty = self.check_stmt(st, if is_last { expected } else { None }, is_last);
            if st_ty == Ty::Never {
                diverged = true;
            }
            if is_last && block.tail.is_none() {
                // Non-semicolon tail control flow yields the block's value (§1).
                if matches!(
                    st,
                    Stmt::If { .. } | Stmt::Match { .. } | Stmt::Block(_) | Stmt::Scope { .. }
                ) {
                    self.pop_scope(block.span);
                    return st_ty;
                }
            }
        }
        let result = if let Some(tail) = &block.tail {
            // If tail is an owned linear ident, returning it consumes it.
            if let ExprKind::Ident(id) = &tail.kind {
                self.consume_linear_ident(&id.name, id.span, false);
            }
            self.check_expr(tail, expected)
        } else if diverged {
            Ty::Never
        } else {
            Ty::Void
        };
        self.pop_scope(block.span);
        result
    }

    fn check_stmt(&mut self, st: &Stmt, expected: Option<&Ty>, is_tail: bool) -> Ty {
        match st {
            Stmt::Let {
                is_ghost,
                pattern,
                ty,
                init,
                else_block,
                span,
            } => {
                let self_ty = self.self_ty().cloned();
                let annot_ty = ty
                    .as_ref()
                    .map(|t| resolve_type_expr(self.pkg, t, self_ty.as_ref(), &self.tparams, self.diags));
                let saved_spec = self.in_spec;
                if *is_ghost {
                    self.in_spec = true;
                }
                let init_ty = self.check_expr(init, annot_ty.as_ref());
                self.in_spec = saved_spec;

                // G001: ghost value cannot flow into executable let.
                if !*is_ghost && !self.in_spec && self.expr_is_ghost(init) {
                    self.diags.push(Diagnostic::new(
                        "G001",
                        init.span,
                        "ghost value cannot flow into executable variable",
                    ));
                }

                let final_ty = annot_ty.unwrap_or_else(|| concretize_lit_ty(&init_ty));
                let borrow_root = self.extract_borrow_root(init);

                // Linear destructuring `let Grant { src, dst, amount } = g;` consumes `g` (§5.6).
                if init_ty.is_linear() {
                    if let ExprKind::Ident(id) = &init.kind {
                        self.consume_linear_ident(&id.name, id.span, false);
                    }
                }

                let refutable = is_pattern_refutable(pattern);
                if refutable && else_block.is_none() {
                    self.diags.push(Diagnostic::new(
                        "R030",
                        *span,
                        "refutable 'let' pattern requires an 'else' block",
                    ));
                }
                if let Some(eb) = else_block {
                    let eb_ty = self.check_block(eb, None);
                    if eb_ty != Ty::Never {
                        self.diags.push(Diagnostic::new(
                            "T042",
                            eb.span,
                            "'let ... else' block must diverge",
                        ));
                    }
                }

                self.bind_pattern(pattern, &final_ty, *is_ghost, borrow_root);
                Ty::Void
            }
            Stmt::Var {
                is_ghost,
                name,
                ty,
                init,
                ..
            } => {
                let self_ty = self.self_ty().cloned();
                let annot_ty = ty
                    .as_ref()
                    .map(|t| resolve_type_expr(self.pkg, t, self_ty.as_ref(), &self.tparams, self.diags));
                let saved_spec = self.in_spec;
                if *is_ghost {
                    self.in_spec = true;
                }
                let init_ty = self.check_expr(init, annot_ty.as_ref());
                self.in_spec = saved_spec;

                if !*is_ghost && !self.in_spec && self.expr_is_ghost(init) {
                    self.diags.push(Diagnostic::new(
                        "G001",
                        init.span,
                        "ghost value cannot flow into executable variable",
                    ));
                }

                let final_ty = annot_ty.unwrap_or_else(|| concretize_lit_ty(&init_ty));
                let lin = if final_ty.is_linear() {
                    LinState::Owned
                } else {
                    LinState::NonLinear
                };
                let borrow_root = self.extract_borrow_root(init);
                self.declare_var(
                    name,
                    LocalVar {
                        ty: final_ty,
                        mutable: true,
                        is_ghost: *is_ghost,
                        mode: Mode::Inout,
                        lin,
                        borrow_root,
                        decl_span: name.span,
                    },
                );
                Ty::Void
            }
            Stmt::Assign {
                target,
                op,
                value,
                span,
            } => {
                // Check ghost non-interference (G001, G003).
                let target_is_ghost = self.expr_is_ghost(target);
                if self.in_spec && !target_is_ghost {
                    self.diags.push(Diagnostic::new(
                        "G003",
                        *span,
                        "ghost code cannot write executable places",
                    ));
                }
                if !target_is_ghost && !self.in_spec && self.expr_is_ghost(value) {
                    self.diags.push(Diagnostic::new(
                        "G001",
                        value.span,
                        "ghost value cannot flow into executable place",
                    ));
                }
                if let Some(root) = place_root_name(target) {
                    if self.frozen_roots.contains(&root) {
                        self.diags.push(Diagnostic::new(
                            "O001",
                            target.span,
                            format!("cannot mutate frozen root '{root}'"),
                        ));
                    }
                    if let Some(lv) = self.vars.get(&root) {
                        if !lv.mutable {
                            self.diags.push(Diagnostic::new(
                                "O001",
                                target.span,
                                format!("cannot assign to immutable binding '{root}'"),
                            ));
                        }
                    }
                }
                let lhs_ty = self.check_expr(target, None);
                let rhs_ty = self.check_expr(value, Some(&lhs_ty));
                if *op == AssignOp::Assign
                    && lhs_ty != Ty::Unknown
                    && rhs_ty != Ty::Unknown
                    && !types_compatible_read(self.pkg, &rhs_ty, &lhs_ty)
                {
                    self.diags.push(Diagnostic::new(
                        "T001",
                        *span,
                        format!(
                            "cannot assign '{}' to place of type '{}'",
                            rhs_ty.display(),
                            lhs_ty.display()
                        ),
                    ));
                }
                Ty::Void
            }
            Stmt::Expr {
                expr,
                has_semi,
                span,
            } => {
                let ty = self.check_expr(expr, None);
                // T040: expression statement ending in `;` must have type `void` (makes T ! E must-use).
                if *has_semi && !matches!(ty, Ty::Void | Ty::Never | Ty::Unknown) {
                    self.diags.push(Diagnostic::new(
                        "T040",
                        *span,
                        format!(
                            "expression statement must have type 'void', found '{}' (results and error unions are must-use)",
                            ty.display()
                        ),
                    ));
                }
                Ty::Void
            }
            Stmt::If {
                cond,
                then_block,
                else_branch,
                span,
            } => {
                let cty = self.check_expr(cond, Some(&Ty::Bool));
                if !matches!(cty, Ty::Bool | Ty::Unknown) {
                    self.diags.push(Diagnostic::new(
                        "T001",
                        cond.span,
                        format!("if condition must be 'bool', found '{}'", cty.display()),
                    ));
                }
                let saved_vars = self.vars.clone();
                let t_ty = self.check_block(then_block, expected);
                let after_then = self.vars.clone();
                self.vars = saved_vars;
                let e_ty = if let Some(eb) = else_branch {
                    match eb {
                        StmtElse::Block(b) => self.check_block(b, expected),
                        StmtElse::If(s) => self.check_stmt(s, expected, is_tail),
                    }
                } else {
                    Ty::Void
                };
                // Merge linear states conservatively if one branch diverged.
                if t_ty == Ty::Never {
                    // Keep else-branch linear state.
                } else if e_ty == Ty::Never {
                    self.vars = after_then;
                }
                let joined = if t_ty == Ty::Never {
                    e_ty
                } else if e_ty == Ty::Never {
                    t_ty
                } else {
                    t_ty
                };
                if !is_tail && !matches!(joined, Ty::Void | Ty::Never | Ty::Unknown) {
                    self.diags.push(Diagnostic::new(
                        "T041",
                        *span,
                        format!(
                            "non-tail 'if' must have type 'void' or diverge, found '{}'",
                            joined.display()
                        ),
                    ));
                }
                joined
            }
            Stmt::Match {
                scrutinee,
                arms,
                span,
            } => {
                let ty = self.check_match(scrutinee, arms, expected);
                if !is_tail && !matches!(ty, Ty::Void | Ty::Never | Ty::Unknown) {
                    self.diags.push(Diagnostic::new(
                        "T041",
                        *span,
                        format!(
                            "non-tail 'match' must have type 'void' or diverge, found '{}'",
                            ty.display()
                        ),
                    ));
                }
                ty
            }
            Stmt::Block(b) => {
                let ty = self.check_block(b, expected);
                if !is_tail && !matches!(ty, Ty::Void | Ty::Never | Ty::Unknown) {
                    self.diags.push(Diagnostic::new(
                        "T041",
                        b.span,
                        format!(
                            "non-tail block must have type 'void' or diverge, found '{}'",
                            ty.display()
                        ),
                    ));
                }
                ty
            }
            Stmt::While {
                cond,
                invariants,
                decreases,
                bound,
                body,
                span,
            } => {
                // G005: executable while guard, bound, and fuel decreases cannot mention ghost/spec forms.
                // G005 takes precedence over T062 (§6.4, M22).
                if !self.in_spec {
                    if let Some(gspan) = self.find_ghost_or_spec_form(cond) {
                        self.diags.push(Diagnostic::new(
                            "G005",
                            gspan,
                            "executable while guard cannot mention ghost state or spec-only forms",
                        ));
                    }
                    if let Some(bnd) = bound {
                        if let Some(gspan) = self.find_ghost_or_spec_form(bnd) {
                            self.diags.push(Diagnostic::new(
                                "G005",
                                gspan,
                                "executable while 'bound' cannot mention ghost state or spec-only forms",
                            ));
                        }
                    }
                    if bound.is_none() {
                        if let Some(dec) = decreases {
                            if let Some(gspan) = self.find_ghost_or_spec_form(dec) {
                                self.diags.push(Diagnostic::new(
                                    "G005",
                                    gspan,
                                    "executable while 'decreases' (used for loop fuel without 'bound') cannot mention ghost state or spec-only forms",
                                ));
                            }
                        } else {
                            self.diags.push(Diagnostic::new(
                                "T062",
                                *span,
                                "executable while loop requires 'decreases' or 'bound'",
                            ));
                        }
                    }
                }

                let _ = self.check_expr(cond, Some(&Ty::Bool));
                let saved_spec = self.in_spec;
                self.in_spec = true;
                for inv in invariants {
                    if expr_mentions_float(inv) {
                        self.diags.push(Diagnostic::new(
                            "T090",
                            inv.span,
                            "floats are forbidden in loop invariants",
                        ));
                    }
                    let _ = self.check_expr(inv, Some(&Ty::Bool));
                }
                if let Some(dec) = decreases {
                    let _ = self.check_expr(dec, None);
                }
                if let Some(bnd) = bound {
                    let _ = self.check_expr(bnd, Some(&Ty::Usize));
                }
                self.in_spec = saved_spec;

                let _ = self.check_block(body, None);
                Ty::Void
            }
            Stmt::For {
                var,
                iter_lo,
                iter_hi,
                invariants,
                body,
                ..
            } => {
                let lo_ty = self.check_expr(iter_lo, None);
                let var_ty = if let Some((hi, _)) = iter_hi {
                    let hi_ty = self.check_expr(hi, Some(&lo_ty));
                    if hi_ty != Ty::IntLit && hi_ty != Ty::Unknown {
                        hi_ty
                    } else {
                        concretize_lit_ty(&lo_ty)
                    }
                } else {
                    match lo_ty {
                        Ty::Array { elem, .. } | Ty::Slice(elem) => *elem,
                        _ => Ty::Usize,
                    }
                };

                let frozen_iter = place_root_name(iter_lo);
                if let Some(r) = &frozen_iter {
                    self.frozen_roots.insert(r.clone());
                }
                self.push_scope();
                self.declare_var(
                    var,
                    LocalVar {
                        ty: var_ty,
                        mutable: false,
                        is_ghost: false,
                        mode: Mode::In,
                        lin: LinState::NonLinear,
                        borrow_root: None,
                        decl_span: var.span,
                    },
                );
                let saved_spec = self.in_spec;
                self.in_spec = true;
                for inv in invariants {
                    if expr_mentions_float(inv) {
                        self.diags.push(Diagnostic::new(
                            "T090",
                            inv.span,
                            "floats are forbidden in loop invariants",
                        ));
                    }
                    let _ = self.check_expr(inv, Some(&Ty::Bool));
                }
                self.in_spec = saved_spec;
                let _ = self.check_block(body, None);
                self.pop_scope(body.span);
                if let Some(r) = &frozen_iter {
                    self.frozen_roots.remove(r);
                }
                Ty::Void
            }
            Stmt::With { bindings, body, .. } => {
                self.push_scope();
                let mut added_frozen = Vec::new();
                let mut added_caps = Vec::new();
                for b in bindings {
                    let bty = self.check_expr(&b.expr, None);
                    if let Some(root) = expr_receiver_root(&b.expr) {
                        if b.mode == RetMode::Inout {
                            self.frozen_roots.insert(root.clone());
                            added_frozen.push(root);
                        } else if b.mode == RetMode::Cap {
                            self.check_cap_not_seized(&root, b.span);
                            self.seized_caps.push(root.clone());
                            added_caps.push(root);
                        }
                    }
                    self.declare_var(
                        &b.name,
                        LocalVar {
                            ty: bty,
                            mutable: b.mode == RetMode::Inout,
                            is_ghost: false,
                            mode: match b.mode {
                                RetMode::Inout => Mode::Inout,
                                RetMode::Cap => Mode::Cap,
                                RetMode::Value => Mode::In,
                            },
                            lin: LinState::NonLinear,
                            borrow_root: None,
                            decl_span: b.span,
                        },
                    );
                }
                let _ = self.check_block(body, None);
                self.pop_scope(body.span);
                for f in added_frozen {
                    self.frozen_roots.remove(&f);
                }
                for _ in added_caps {
                    self.seized_caps.pop();
                }
                Ty::Void
            }
            Stmt::Scope {
                cap_name,
                spawns,
                join_block,
                span,
            } => {
                if spawns.is_empty() || spawns.len() > 64 {
                    self.diags.push(Diagnostic::new(
                        "S002",
                        *span,
                        format!("scope must have 1..=64 spawns, found {}", spawns.len()),
                    ));
                }
                self.check_cap_not_seized(&cap_name.name, cap_name.span);
                self.seized_caps.push(cap_name.name.clone());

                // Check all spawn arguments as ONE combined loan set (§5.3, §7.3, O001, O004, O010, O020).
                let mut all_args: Vec<(&Arg, usize)> = Vec::new();
                let mut spawn_ret_tys = Vec::new();
                for (job_idx, sp) in spawns.iter().enumerate() {
                    let callee_name = sp.callee.dotted();
                    self.record_call(&callee_name);
                    let ret_ty = self
                        .pkg
                        .lookup_fn(&callee_name)
                        .map(|f| f.ret.ty.clone())
                        .unwrap_or(Ty::Unknown);
                    spawn_ret_tys.push((sp.name.clone(), ret_ty));
                    for a in &sp.args {
                        let aty = self.check_expr(&a.expr, None);
                        // O010: views and `from` results never cross a spawn.
                        if aty.is_view() || self.is_borrowed_local(&a.expr) {
                            self.diags.push(Diagnostic::new(
                                "O010",
                                a.span,
                                "view or 'from'-borrowed value cannot cross a 'spawn' boundary",
                            ));
                        }
                        all_args.push((a, job_idx));
                    }
                }
                self.check_loan_set(&all_args, true);

                self.seized_caps.pop();

                self.push_scope();
                for (name, ty) in spawn_ret_tys {
                    let lin = if ty.is_linear() {
                        LinState::Owned
                    } else {
                        LinState::NonLinear
                    };
                    self.declare_var(
                        &name,
                        LocalVar {
                            ty,
                            mutable: false,
                            is_ghost: false,
                            mode: Mode::Take,
                            lin,
                            borrow_root: None,
                            decl_span: name.span,
                        },
                    );
                }
                let res = self.check_block(join_block, expected);
                self.pop_scope(join_block.span);
                res
            }
            Stmt::Return(val, span) => {
                let expected_ok = match &self.func.ret.ty {
                    Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
                    other => other.clone(),
                };
                if let Some(e) = val {
                    if !self.in_spec && self.expr_is_ghost(e) {
                        self.diags.push(Diagnostic::new(
                            "G001",
                            e.span,
                            "ghost value cannot flow into executable return",
                        ));
                    }
                    if let ExprKind::Ident(id) = &e.kind {
                        self.consume_linear_ident(&id.name, id.span, false);
                    }
                    let _ = self.check_expr(e, Some(&expected_ok));
                }
                self.check_linear_exit(false, *span);
                Ty::Never
            }
            Stmt::Fail(val, span) => {
                if !self.in_spec && self.expr_is_ghost(val) {
                    self.diags.push(Diagnostic::new(
                        "G001",
                        val.span,
                        "ghost value cannot flow into 'fail'",
                    ));
                }
                let expected_err = match &self.func.ret.ty {
                    Ty::ErrorUnion { err, .. } => Some(err.as_ref().clone()),
                    _ => None,
                };
                let _ = self.check_expr(val, expected_err.as_ref());
                self.check_linear_exit(true, *span);
                Ty::Never
            }
            Stmt::Break(_) | Stmt::Continue(_) => Ty::Never,
            Stmt::Assert(e, span) => {
                if expr_mentions_float(e) {
                    self.diags.push(Diagnostic::new(
                        "T090",
                        *span,
                        "floating-point values are forbidden in 'assert'",
                    ));
                }
                let saved = self.in_spec;
                self.in_spec = true;
                let _ = self.check_expr(e, Some(&Ty::Bool));
                self.in_spec = saved;
                Ty::Void
            }
            Stmt::Defer { is_err, body, .. } => {
                let saved_defer = self.in_defer;
                self.in_defer = true;
                // Track `defer/errdefer ... take x ...` transitions (§5.6).
                let mut taken = Vec::new();
                match body {
                    DeferBody::Expr(e) => {
                        collect_taken_idents(e, &mut taken);
                        let _ = self.check_expr(e, None);
                    }
                    DeferBody::Block(b) => {
                        for s in &b.stmts {
                            if let Stmt::Expr { expr, .. } = s {
                                collect_taken_idents(expr, &mut taken);
                            }
                        }
                        let _ = self.check_block(b, None);
                    }
                }
                self.in_defer = saved_defer;
                for (name, sp) in taken {
                    if let Some(v) = self.vars.get_mut(&name) {
                        if v.ty.is_linear() {
                            match v.lin {
                                LinState::Owned => {
                                    v.lin = if *is_err {
                                        LinState::ErrReserved
                                    } else {
                                        LinState::Reserved
                                    };
                                }
                                LinState::BorrowedIn => {
                                    self.diags.push(Diagnostic::new(
                                        "K031",
                                        sp,
                                        format!("cannot consume unowned linear value '{name}'"),
                                    ));
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Ty::Void
            }
        }
    }

    fn check_match(&mut self, scrutinee: &Expr, arms: &[MatchArm], expected: Option<&Ty>) -> Ty {
        let sty = self.check_expr(scrutinee, None);
        let mut arm_ty = Ty::Never;
        for arm in arms {
            self.push_scope();
            self.bind_pattern(&arm.pattern, &sty, false, None);
            if let Some(g) = &arm.guard {
                let _ = self.check_expr(g, Some(&Ty::Bool));
            }
            let ty = match &arm.body {
                ArmBody::Block(b) => self.check_block(b, expected),
                ArmBody::Expr(e) => self.check_expr(e, expected),
                ArmBody::Jump(_) => Ty::Never,
            };
            self.pop_scope(arm.span);
            if arm_ty == Ty::Never && ty != Ty::Never {
                arm_ty = ty;
            }
        }
        arm_ty
    }

    fn check_expr(&mut self, expr: &Expr, expected: Option<&Ty>) -> Ty {
        match &expr.kind {
            ExprKind::Lit(lit) => match lit {
                Literal::Int(v, _) => {
                    if let Some(exp) = expected {
                        if let Some((lo, hi)) = exp.int_bounds() {
                            let val = *v as i128;
                            if val < lo || val > hi {
                                self.diags.push(Diagnostic::new(
                                    "T011",
                                    expr.span,
                                    format!(
                                        "integer literal {val} out of range for '{}' ([{lo}, {hi}])",
                                        exp.display()
                                    ),
                                ));
                            }
                            return exp.clone();
                        }
                        if *exp == Ty::Int {
                            return Ty::Int;
                        }
                    }
                    Ty::IntLit
                }
                Literal::Float(_, _) => {
                    if let Some(exp) = expected {
                        if exp.is_float() {
                            return exp.clone();
                        }
                    }
                    Ty::FloatLit
                }
                Literal::Char(_, _) => {
                    if let Some(exp) = expected {
                        if exp.is_int() {
                            return exp.clone();
                        }
                    }
                    Ty::IntLit
                }
                Literal::Str(_, _) => Ty::Str,
                Literal::ByteStr(bytes, _) => Ty::Array {
                    elem: Box::new(Ty::U8),
                    len: ConstVal::Int(bytes.len() as i128),
                },
                Literal::Bool(_) => Ty::Bool,
            },
            ExprKind::Ident(id) => {
                if id.name == "result" && self.in_spec {
                    return match &self.func.ret.ty {
                        Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
                        other => other.clone(),
                    };
                }
                if id.name == "error" && self.in_spec {
                    return match &self.func.ret.ty {
                        Ty::ErrorUnion { err, .. } => err.as_ref().clone(),
                        _ => Ty::Unknown,
                    };
                }
                if let Some(v) = self.vars.get(&id.name) {
                    if v.lin == LinState::Moved {
                        self.diags.push(Diagnostic::new(
                            "K030",
                            id.span,
                            format!("use of moved linear value '{}'", id.name),
                        ));
                    }
                    return v.ty.clone();
                }
                if let Some(c) = self.pkg.consts.get(&id.name) {
                    return c.ty.clone();
                }
                if let Some(ct) = self.const_param_types.get(&id.name) {
                    return ct.clone();
                }
                if let Some(gt) = self.ghost_index_params.get(&id.name) {
                    if !self.in_spec {
                        self.diags.push(Diagnostic::new(
                            "T063",
                            id.span,
                            format!(
                                "erased ghost index parameter '{}' cannot be read in runtime code (use 'const' for runtime value parameters)",
                                id.name
                            ),
                        ));
                    }
                    return gt.clone();
                }
                if id.name == "Self" {
                    return self.self_ty().cloned().unwrap_or(Ty::Unknown);
                }
                if self.pkg.structs.contains_key(&id.name)
                    || self.pkg.enums.contains_key(&id.name)
                    || self.pkg.types.contains_key(&id.name)
                    || self.pkg.lookup_fn(&id.name).is_some()
                    || matches!(
                        id.name.as_str(),
                        "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64"
                            | "f32" | "f64" | "bool" | "Option" | "Result" | "Some" | "None"
                            | "Ok" | "Err" | "Spsc" | "Vec" | "Pool" | "HashMap" | "Box" | "old"
                    )
                {
                    return Ty::Unknown;
                }
                self.diags.push(Diagnostic::new(
                    "R001",
                    id.span,
                    format!("unresolved identifier '{}'", id.name),
                ));
                Ty::Unknown
            }
            ExprKind::DotIdent(id) => {
                if let Some(exp) = expected {
                    match exp {
                        Ty::Option(_) if matches!(id.name.as_str(), "None" | "Some") => {
                            return exp.clone();
                        }
                        Ty::Enum { name, .. } => {
                            if let Some(e) = self.pkg.enums.get(name) {
                                if !e.variants.iter().any(|v| v.name == id.name) {
                                    self.diags.push(Diagnostic::new(
                                        "R001",
                                        id.span,
                                        format!("enum '{}' has no variant '{}'", name, id.name),
                                    ));
                                }
                            }
                            return exp.clone();
                        }
                        _ => {}
                    }
                }
                expected.cloned().unwrap_or(Ty::Unknown)
            }
            ExprKind::Paren(inner) => self.check_expr(inner, expected),
            ExprKind::ArrayList(elems) => {
                let elem_exp = match expected {
                    Some(Ty::Array { elem, .. } | Ty::Slice(elem)) => Some(elem.as_ref()),
                    _ => None,
                };
                let mut elem_ty = Ty::Unknown;
                for e in elems {
                    let t = self.check_expr(e, elem_exp);
                    if elem_ty == Ty::Unknown {
                        elem_ty = concretize_lit_ty(&t);
                    }
                }
                Ty::Array {
                    elem: Box::new(elem_ty),
                    len: ConstVal::Int(elems.len() as i128),
                }
            }
            ExprKind::ArrayRepeat { elem, len } => {
                let elem_exp = match expected {
                    Some(Ty::Array { elem, .. }) => Some(elem.as_ref()),
                    _ => None,
                };
                let ety = concretize_lit_ty(&self.check_expr(elem, elem_exp));
                let _ = self.check_expr(len, Some(&Ty::Usize));
                let mut eval = ComptimeEval::with_params(self.pkg, &self.tparams);
                let lval = eval
                    .eval_expr(len)
                    .unwrap_or_else(|_| ConstVal::Expr(expr_compact(len)));
                Ty::Array {
                    elem: Box::new(ety),
                    len: lval,
                }
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Neg => {
                    let t = self.check_expr(inner, expected);
                    if t.is_unsigned() && !self.in_spec {
                        self.diags.push(Diagnostic::new(
                            "T001",
                            expr.span,
                            format!("unary '-' requires signed integer or float, found '{}'", t.display()),
                        ));
                    }
                    t
                }
                UnaryOp::Not => {
                    let _ = self.check_expr(inner, Some(&Ty::Bool));
                    Ty::Bool
                }
                UnaryOp::BitNot => self.check_expr(inner, expected),
                UnaryOp::Copy => {
                    let t = self.check_expr(inner, expected);
                    if t.is_linear() {
                        self.diags.push(Diagnostic::new(
                            "K031",
                            expr.span,
                            format!("cannot copy linear type '{}'", t.display()),
                        ));
                    }
                    t
                }
                UnaryOp::Try => {
                    let inner_ty = self.check_expr(inner, None);
                    // T080: check error union tag widening (§7.1, M10).
                    if let Ty::ErrorUnion { ok, err: src_err } = inner_ty {
                        if let Ty::ErrorUnion { err: dst_err, .. } = &self.func.ret.ty {
                            self.check_error_widening(&src_err, dst_err, expr.span);
                        }
                        // `try` is a potential failure exit: check linear errdefer states (K032).
                        self.check_linear_exit(true, expr.span);
                        *ok
                    } else if inner_ty != Ty::Unknown {
                        self.diags.push(Diagnostic::new(
                            "T001",
                            expr.span,
                            format!("'try' requires an error union 'T ! E', found '{}'", inner_ty.display()),
                        ));
                        Ty::Unknown
                    } else {
                        Ty::Unknown
                    }
                }
            },
            ExprKind::Binary { op, left, right } => {
                let lt = self.check_expr(left, None);
                let rt = self.check_expr(right, if lt != Ty::IntLit && lt != Ty::Unknown { Some(&lt) } else { None });
                match op {
                    BinOp::Imply | BinOp::And | BinOp::Or => Ty::Bool,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        Ty::Bool
                    }
                    _ => {
                        if lt != Ty::IntLit && lt != Ty::Unknown {
                            lt.unrefine().clone()
                        } else if rt != Ty::IntLit && rt != Ty::Unknown {
                            rt.unrefine().clone()
                        } else {
                            expected.cloned().unwrap_or(Ty::IntLit)
                        }
                    }
                }
            }
            ExprKind::Field { base, field } => {
                let bty = self.check_expr(base, None);
                match bty.unrefine() {
                    Ty::Slice(_) | Ty::Str | Ty::Array { .. } if field.name == "len" => Ty::Usize,
                    Ty::Struct { name, targs, .. } => {
                        if let Some(s) = self.pkg.structs.get(name) {
                            let (tm, cm) = build_subst_maps(&s.tparams, targs);
                            if let Some(f) = s.fields.iter().find(|f| f.name == field.name) {
                                return f.ty.subst(&tm, &cm);
                            }
                        }
                        Ty::Unknown
                    }
                    Ty::Cap { name } => {
                        if let Some(c) = self.pkg.caps.get(name) {
                            if let Some(f) = c.fields.iter().find(|f| f.name == field.name) {
                                return Ty::Cap {
                                    name: f.cap_ty.clone(),
                                };
                            }
                        }
                        Ty::Unknown
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Bracket { base, args } => self.check_bracket(base, args, expr.span),
            ExprKind::Call { callee, args } => self.check_call(callee, args, expr.span),
            ExprKind::StructLit { head, fields } => {
                let sty = self.resolve_struct_head(head, expr.span);
                let (tm, cm, sinfo) = match &sty {
                    Ty::Struct { name, targs, .. } => {
                        if let Some(s) = self.pkg.structs.get(name) {
                            let (tm, cm) = build_subst_maps(&s.tparams, targs);
                            (tm, cm, Some(s))
                        } else {
                            (BTreeMap::new(), BTreeMap::new(), None)
                        }
                    }
                    _ => (BTreeMap::new(), BTreeMap::new(), None),
                };
                for f in fields {
                    let fty = sinfo.and_then(|s| {
                        s.fields
                            .iter()
                            .find(|fd| fd.name == f.name.name)
                            .map(|fd| fd.ty.subst(&tm, &cm))
                    });
                    if let Some(val) = &f.value {
                        let _ = self.check_expr(val, fty.as_ref());
                    } else if !self.vars.contains_key(&f.name.name) {
                        self.diags.push(Diagnostic::new(
                            "R001",
                            f.name.span,
                            format!("unresolved shorthand field '{}'", f.name.name),
                        ));
                    }
                }
                sty
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let _ = self.check_expr(cond, Some(&Ty::Bool));
                let t_ty = self.check_block(then_block, expected);
                let e_ty = match else_branch.as_ref() {
                    ElseBranch::Block(b) => self.check_block(b, expected),
                    ElseBranch::If(e) => self.check_expr(e, expected),
                };
                if t_ty != Ty::Never && t_ty != Ty::Unknown {
                    t_ty
                } else {
                    e_ty
                }
            }
            ExprKind::Match { scrutinee, arms } => self.check_match(scrutinee, arms, expected),
            ExprKind::Quant {
                var, range, body, ..
            } => {
                let _ = self.check_expr(&range.lo, None);
                let _ = self.check_expr(&range.hi, None);
                self.push_scope();
                self.declare_var(
                    var,
                    LocalVar {
                        ty: Ty::Int,
                        mutable: false,
                        is_ghost: true,
                        mode: Mode::In,
                        lin: LinState::NonLinear,
                        borrow_root: None,
                        decl_span: var.span,
                    },
                );
                let _ = self.check_expr(body, Some(&Ty::Bool));
                self.pop_scope(expr.span);
                Ty::Bool
            }
            ExprKind::Reduce {
                var, range, body, ..
            } => {
                let _ = self.check_expr(&range.lo, None);
                let _ = self.check_expr(&range.hi, None);
                self.push_scope();
                self.declare_var(
                    var,
                    LocalVar {
                        ty: Ty::Int,
                        mutable: false,
                        is_ghost: true,
                        mode: Mode::In,
                        lin: LinState::NonLinear,
                        borrow_root: None,
                        decl_span: var.span,
                    },
                );
                let _ = self.check_expr(body, None);
                self.pop_scope(expr.span);
                Ty::Int
            }
            ExprKind::AtCall { func, args } => {
                for a in args {
                    let _ = self.check_expr(&a.expr, None);
                }
                match func {
                    AtFn::SizeOf | AtFn::AlignOf => Ty::Usize,
                    AtFn::Bitcast => {
                        if let Some(first) = args.first() {
                            self.expr_as_ty(&first.expr)
                        } else {
                            Ty::Unknown
                        }
                    }
                    AtFn::WrapAdd
                    | AtFn::WrapSub
                    | AtFn::WrapMul
                    | AtFn::WrapShl
                    | AtFn::SatAdd
                    | AtFn::SatSub
                    | AtFn::SatMul => args
                        .first()
                        .map(|a| self.check_expr(&a.expr, expected))
                        .unwrap_or(Ty::Unknown),
                }
            }
        }
    }

    /// R-INST disambiguation: generic instantiation vs indexing/slicing (§3.6).
    fn check_bracket(&mut self, base: &Expr, args: &[IndexArg], span: Span) -> Ty {
        if let ExprKind::Ident(id) = &base.kind {
            // Check generic struct/enum/fn instantiation.
            if let Some(s) = self.pkg.structs.get(&id.name).cloned() {
                let targs = self.eval_instantiation_args(&s.name, &s.tparams, args, s.is_affine, span);
                return Ty::Struct {
                    name: s.name,
                    targs,
                    kind: s.kind,
                };
            }
            if id.name == "Spsc" {
                // K012: Spsc[T, N] requires non-linear T.
                if let Some(IndexArg::Expr(first)) = args.first() {
                    let elem_ty = self.expr_as_ty(first);
                    if elem_ty.is_linear() {
                        self.diags.push(Diagnostic::new(
                            "K012",
                            first.span,
                            format!(
                                "Spsc element type '{}' cannot be linear",
                                elem_ty.display()
                            ),
                        ));
                    }
                }
                return Ty::Struct {
                    name: "Spsc".into(),
                    targs: Vec::new(),
                    kind: StructKind::Plain,
                };
            }
            if let Some(f) = self.pkg.lookup_fn(&id.name).cloned() {
                let _ = self.eval_instantiation_args(&f.name, &f.tparams, args, false, span);
                return Ty::Unknown;
            }
        }

        // Otherwise: indexing or slicing (T050).
        let bty = self.check_expr(base, None);
        if args.len() != 1 {
            self.diags.push(Diagnostic::new(
                "T050",
                span,
                format!("indexing requires exactly 1 index argument, found {}", args.len()),
            ));
            return Ty::Unknown;
        }
        match &args[0] {
            IndexArg::Expr(idx) => {
                let _ = self.check_expr(idx, Some(&Ty::Usize));
                match bty.unrefine() {
                    Ty::Array { elem, .. } | Ty::Slice(elem) => elem.as_ref().clone(),
                    Ty::Str => Ty::U8,
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.diags.push(Diagnostic::new(
                            "T050",
                            span,
                            format!("cannot index type '{}'", other.display()),
                        ));
                        Ty::Unknown
                    }
                }
            }
            IndexArg::Range { lo, hi, .. } => {
                if let Some(l) = lo {
                    let _ = self.check_expr(l, Some(&Ty::Usize));
                }
                if let Some(h) = hi {
                    let _ = self.check_expr(h, Some(&Ty::Usize));
                }
                match bty.unrefine() {
                    Ty::Array { elem, .. } | Ty::Slice(elem) => Ty::Slice(elem.clone()),
                    Ty::Str => Ty::Str,
                    _ => Ty::Unknown,
                }
            }
        }
    }

    fn eval_instantiation_args(
        &mut self,
        item_name: &str,
        tparams: &[ResolvedTParam],
        args: &[IndexArg],
        is_affine: bool,
        span: Span,
    ) -> Vec<TyArg> {
        if tparams.len() != args.len() {
            self.diags.push(Diagnostic::new(
                "R040",
                span,
                format!(
                    "generic '{}' expects {} type/const arguments, found {}",
                    item_name,
                    tparams.len(),
                    args.len()
                ),
            ));
            return Vec::new();
        }
        let mut out = Vec::new();
        for (tp, arg) in tparams.iter().zip(args.iter()) {
            let IndexArg::Expr(expr) = arg else {
                self.diags.push(Diagnostic::new(
                    "R040",
                    span,
                    "range cannot be used as a generic argument",
                ));
                continue;
            };
            if tp.is_ghost_index {
                if expr_mentions_float(expr) {
                    self.diags.push(Diagnostic::new(
                        "T090",
                        expr.span,
                        format!(
                            "floating-point values are forbidden in ghost index argument for '{}'",
                            tp.name
                        ),
                    ));
                }
                let saved_spec = self.in_spec;
                self.in_spec = true;
                let _ = self.check_expr(expr, tp.const_ty.as_ref());
                self.in_spec = saved_spec;
                let cv = if let ExprKind::Lit(Literal::Int(v, _)) = &expr.kind {
                    ConstVal::Int(*v as i128)
                } else {
                    ConstVal::Expr(format!("__idx_{}", tp.name))
                };
                out.push(TyArg::Const(cv));
                continue;
            }
            if tp.is_const {
                let mut eval = ComptimeEval::with_params(self.pkg, &self.tparams);
                match eval.eval_expr(expr) {
                    Ok(cv) => {
                        // C010: check refined const parameter predicate at instantiation! (M06)
                        if let (Some(Ty::Refinement { name: rname, .. }), ConstVal::Int(n)) =
                            (&tp.const_ty, &cv)
                        {
                            if let Some(tinfo) = self.pkg.types.get(rname) {
                                if let Some(pred) = &tinfo.refinement {
                                    let mut pev = ComptimeEval::new(self.pkg);
                                    pev.bind("self", ConstVal::Int(*n));
                                    if matches!(pev.eval_expr(pred), Ok(ConstVal::Bool(false))) {
                                        self.diags.push(Diagnostic::new(
                                            "C010",
                                            expr.span,
                                            format!(
                                                "const argument {} violates refinement '{}' for parameter '{}'",
                                                n, rname, tp.name
                                            ),
                                        ));
                                    }
                                }
                            }
                        }
                        out.push(TyArg::Const(cv));
                    }
                    Err(d) => {
                        self.diags.push(d);
                        out.push(TyArg::Const(ConstVal::Expr(expr_compact(expr))));
                    }
                }
            } else {
                let ty = self.expr_as_ty(expr);
                // K010: type parameters cannot be instantiated with linear types unless @affine std.
                if ty.is_linear() && !is_affine {
                    self.diags.push(Diagnostic::new(
                        "K010",
                        expr.span,
                        format!(
                            "linear type '{}' cannot instantiate non-affine type parameter '{}'",
                            ty.display(),
                            tp.name
                        ),
                    ));
                }
                out.push(TyArg::Type(ty));
            }
        }
        out
    }

    fn check_call(&mut self, callee: &Expr, args: &[Arg], span: Span) -> Ty {
        // Check combined call loan set (O001, O020).
        let arg_pairs: Vec<(&Arg, usize)> = args.iter().map(|a| (a, 0)).collect();
        self.check_loan_set(&arg_pairs, false);

        // Handle `take` argument consumption (K030, K031).
        for a in args {
            if a.mode == Mode::Take {
                if let ExprKind::Ident(id) = &a.expr.kind {
                    self.consume_linear_ident(&id.name, id.span, false);
                }
            }
            if a.mode == Mode::Cap {
                let cpath = expr_compact(&a.expr);
                self.check_cap_not_seized(&cpath, a.span);
            }
        }

        // Case 1: Method / associated call `recv.method(args)`.
        if let ExprKind::Field { base, field } = &callee.kind {
            // Built-in `.expect("reason")` on `?T` or `T ! E` (§7.1).
            if field.name == "expect" {
                let rty = self.check_expr(base, None);
                if let Some(a0) = args.first() {
                    if let ExprKind::Lit(Literal::Str(reason, _)) = &a0.expr.kind {
                        self.summary.expect_sites.push(ExpectSite {
                            fn_name: self.func.key.clone(),
                            reason: reason.clone(),
                            span,
                        });
                    }
                    let _ = self.check_expr(&a0.expr, Some(&Ty::Str));
                }
                return match rty {
                    Ty::Option(inner) => *inner,
                    Ty::ErrorUnion { ok, .. } => *ok,
                    _ => Ty::Unknown,
                };
            }

            // Built-in conversions `u32.exact(x)`, `u32.wrap(x)`, `u32.check(x)`, `R.check(x)`.
            if let ExprKind::Ident(ty_id) = &base.kind {
                if let Some(prim) = parse_prim_ty(&ty_id.name) {
                    for a in args {
                        let _ = self.check_expr(&a.expr, None);
                    }
                    return match field.name.as_str() {
                        "exact" | "wrap" | "round" => prim,
                        "check" => Ty::Option(Box::new(prim)),
                        _ => Ty::Unknown,
                    };
                }
                if let Some(tinfo) = self.pkg.types.get(&ty_id.name) {
                    if field.name == "check" {
                        for a in args {
                            let _ = self.check_expr(&a.expr, Some(&tinfo.base_ty));
                        }
                        return Ty::Option(Box::new(Ty::Refinement {
                            name: tinfo.name.clone(),
                            base: Box::new(tinfo.base_ty.clone()),
                            targs: Vec::new(),
                        }));
                    }
                }
                // Static `Spsc.close(...)` etc.
                if ty_id.name == "Spsc" && field.name == "close" {
                    for a in args {
                        let _ = self.check_expr(&a.expr, None);
                    }
                    return Ty::Void;
                }
            }

            // Associated call on generic type: `RingBuf[u32, 4].new(0)` or `Spsc[Msg, 64].open(cap alloc)`.
            let recv_ty = self.check_expr(base, None);
            if let Ty::Struct { name, targs, .. } = &recv_ty {
                if name == "Spsc" && field.name == "open" {
                    for a in args {
                        let _ = self.check_expr(&a.expr, None);
                    }
                    return Ty::ErrorUnion {
                        ok: Box::new(Ty::Struct {
                            name: "Chan".into(),
                            targs: targs.clone(),
                            kind: StructKind::Linear,
                        }),
                        err: Box::new(Ty::Enum {
                            name: "AllocErr".into(),
                            targs: Vec::new(),
                        }),
                    };
                }
                if let Some(method) = self.pkg.lookup_method(name, &field.name).cloned() {
                    self.record_call(&method.key);
                    if method.kind == FnKind::Ghost && !self.in_spec {
                        self.diags.push(Diagnostic::new(
                            "G002",
                            span,
                            format!("executable code cannot call ghost fn '{}'", method.key),
                        ));
                    }
                    let (tm, cm) = build_subst_maps(&method.owner_tparams, targs);
                    let has_self = method.params.first().is_some_and(|p| p.name == "self");
                    let param_slice = if has_self {
                        // Receiver `self` is passed implicitly!
                        // Check receiver `inout` vs immutable.
                        if method.params[0].mode == Mode::Inout {
                            if let Some(root) = place_root_name(base) {
                                if self.frozen_roots.contains(&root) {
                                    self.diags.push(Diagnostic::new(
                                        "O001",
                                        base.span,
                                        format!("cannot borrow frozen root '{root}' as inout"),
                                    ));
                                }
                            }
                        }
                        &method.params[1..]
                    } else {
                        &method.params[..]
                    };
                    self.check_call_args(&method.key, param_slice, args, &tm, &cm, span);
                    return method.ret.ty.subst(&tm, &cm);
                }
            }
            if let Ty::Cap { name } = &recv_ty {
                if let Some(cinfo) = self.pkg.caps.get(name).cloned() {
                    if let Some(m) = cinfo.methods.iter().find(|m| m.name == field.name) {
                        for (p, a) in m.params.iter().skip(1).zip(args.iter()) {
                            let _ = self.check_expr(&a.expr, Some(&p.ty));
                        }
                        return m.ret.ty.clone();
                    }
                }
                // Check if calling on a generic type parameter with a trait bound -> witness call!
            }
            if let Ty::TypeParam(tp_name) = &recv_ty {
                if self
                    .type_param_bounds
                    .get(tp_name)
                    .is_some_and(|bs| !bs.is_empty())
                {
                    self.summary.may_call_witness.insert(self.func.key.clone());
                }
            }
            for a in args {
                let _ = self.check_expr(&a.expr, None);
            }
            return Ty::Unknown;
        }

        // Case 2: Direct function / primitive cast call `f(args)`.
        if let ExprKind::Ident(id) = &callee.kind {
            if id.name == "old" {
                if let Some(a0) = args.first() {
                    return self.check_expr(&a0.expr, None);
                }
                return Ty::Unknown;
            }
            if let Some(prim) = parse_prim_ty(&id.name) {
                for a in args {
                    let _ = self.check_expr(&a.expr, None);
                }
                return prim;
            }
            if let Some(tinfo) = self.pkg.types.get(&id.name).cloned() {
                for a in args {
                    let _ = self.check_expr(&a.expr, Some(&tinfo.base_ty));
                }
                return Ty::Refinement {
                    name: tinfo.name,
                    base: Box::new(tinfo.base_ty),
                    targs: Vec::new(),
                };
            }
            if let Some(target_fn) = self.pkg.lookup_fn(&id.name).cloned() {
                self.record_call(&target_fn.key);
                if target_fn.kind == FnKind::Ghost && !self.in_spec {
                    self.diags.push(Diagnostic::new(
                        "G002",
                        span,
                        format!("executable code cannot call ghost fn '{}'", target_fn.key),
                    ));
                }
                let tm = BTreeMap::new();
                let cm = BTreeMap::new();
                self.check_call_args(&target_fn.key, &target_fn.params, args, &tm, &cm, span);
                return target_fn.ret.ty.clone();
            }
        }

        for a in args {
            let _ = self.check_expr(&a.expr, None);
        }
        Ty::Unknown
    }

    fn check_call_args(
        &mut self,
        callee_key: &str,
        params: &[ResolvedParam],
        args: &[Arg],
        tm: &BTreeMap<String, Ty>,
        cm: &BTreeMap<String, ConstVal>,
        span: Span,
    ) {
        if params.len() != args.len() {
            self.diags.push(Diagnostic::new(
                "T001",
                span,
                format!(
                    "'{}' expects {} argument(s), found {}",
                    callee_key,
                    params.len(),
                    args.len()
                ),
            ));
            return;
        }
        for (p, a) in params.iter().zip(args.iter()) {
            let pty = p.ty.subst(tm, cm);
            if p.mode != a.mode {
                self.diags.push(Diagnostic::new(
                    "O001",
                    a.span,
                    format!(
                        "argument for parameter '{}' requires mode '{}', found '{}'",
                        p.name,
                        p.mode.as_str(),
                        a.mode.as_str()
                    ),
                ));
            }
            let aty = self.check_expr(&a.expr, Some(&pty));
            // §4.4: `inout` mode invariance — exact type match required!
            if p.mode == Mode::Inout
                && aty != Ty::Unknown
                && pty != Ty::Unknown
                && aty != pty
            {
                self.diags.push(Diagnostic::new(
                    "T001",
                    a.span,
                    format!(
                        "'inout' argument type '{}' must match parameter type '{}' exactly",
                        aty.display(),
                        pty.display()
                    ),
                ));
            }
        }
    }

    /// Law of Exclusivity (O001, O004, O020) across a call or scope loan set (§5.3, §7.2, §7.3).
    fn check_loan_set(&mut self, args: &[(&Arg, usize)], is_scope: bool) {
        let mut loans: Vec<(Mode, PlacePath, Span, usize)> = Vec::new();
        for &(a, job_idx) in args {
            if let Some(pp) = extract_place_path(&a.expr) {
                loans.push((a.mode, pp, a.span, job_idx));
            }
        }

        for i in 0..loans.len() {
            for j in (i + 1)..loans.len() {
                let (m1, p1, s1, j1) = &loans[i];
                let (m2, p2, s2, j2) = &loans[j];
                if paths_overlap(p1, p2) {
                    if *m1 == Mode::Cap || *m2 == Mode::Cap {
                        self.diags.push(Diagnostic::new(
                            "O020",
                            *s2,
                            format!(
                                "overlapping capability loan on '{}' conflicts with earlier loan on '{}'",
                                p2.display(),
                                p1.display()
                            ),
                        ));
                    } else if *m1 == Mode::Inout || *m2 == Mode::Inout {
                        self.diags.push(Diagnostic::new(
                            "O001",
                            *s2,
                            format!(
                                "exclusive 'inout' loan on '{}' conflicts with overlapping loan on '{}'",
                                p2.display(),
                                p1.display()
                            ),
                        ));
                    }
                } else if is_scope
                    && j1 != j2
                    && p1.root == p2.root
                    && (*m1 == Mode::Inout || *m2 == Mode::Inout)
                {
                    // O004: sibling spawns taking disjoint `inout r.f1` & `inout r.f2`
                    // are allowed ONLY if `r`'s struct declares no `invariant`.
                    if let Some(v) = self.vars.get(&p1.root) {
                        if let Ty::Struct { name, .. } = &v.ty {
                            if self
                                .pkg
                                .structs
                                .get(name)
                                .is_some_and(|s| !s.invariants.is_empty())
                            {
                                self.diags.push(Diagnostic::new(
                                    "O004",
                                    *s1,
                                    format!(
                                        "sibling spawns cannot split 'inout' fields of '{}' because struct '{}' declares an invariant",
                                        p1.root, name
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    fn check_cap_not_seized(&mut self, cap_path: &str, span: Span) {
        let p = PlacePath::from_dotted(cap_path);
        for seized in &self.seized_caps {
            let sp = PlacePath::from_dotted(seized);
            if paths_overlap(&p, &sp) {
                self.diags.push(Diagnostic::new(
                    "O020",
                    span,
                    format!("capability '{cap_path}' is already seized by enclosing '{seized}'"),
                ));
            }
        }
    }

    fn check_error_widening(&mut self, src: &Ty, dst: &Ty, span: Span) {
        if src == dst {
            return;
        }
        let (Ty::Enum { name: sn, .. }, Ty::Enum { name: dn, .. }) = (src, dst) else {
            return;
        };
        let (Some(se), Some(de)) = (self.pkg.enums.get(sn), self.pkg.enums.get(dn)) else {
            return;
        };
        for sv in &se.variants {
            let matched = de
                .variants
                .iter()
                .any(|dv| dv.name == sv.name && dv.payload == sv.payload);
            if !matched {
                self.diags.push(Diagnostic::new(
                    "T080",
                    span,
                    format!(
                        "cannot widen error '{}' to '{}': missing variant '{}'",
                        sn, dn, sv.name
                    ),
                ));
                return;
            }
        }
    }

    fn consume_linear_ident(&mut self, name: &str, span: Span, _in_defer: bool) {
        if self.in_defer {
            return;
        }
        if let Some(v) = self.vars.get_mut(name) {
            if !v.ty.is_linear() {
                return;
            }
            match v.lin {
                LinState::Owned => v.lin = LinState::Moved,
                LinState::ErrReserved => v.lin = LinState::ErrReservedConsumedOnSuccess,
                LinState::Reserved => {
                    self.diags.push(Diagnostic::new(
                        "K030",
                        span,
                        format!("linear value '{name}' is already reserved by 'defer'"),
                    ));
                }
                LinState::Moved | LinState::ErrReservedConsumedOnSuccess => {
                    self.diags.push(Diagnostic::new(
                        "K030",
                        span,
                        format!("linear value '{name}' was already consumed"),
                    ));
                }
                LinState::BorrowedIn => {
                    self.diags.push(Diagnostic::new(
                        "K031",
                        span,
                        format!(
                            "cannot consume linear value '{name}' passed without 'take'"
                        ),
                    ));
                }
                LinState::NonLinear => {}
            }
        }
    }

    fn resolve_struct_head(&mut self, head: &Expr, span: Span) -> Ty {
        match &head.kind {
            ExprKind::Ident(id) => {
                if id.name == "Self" {
                    return self.self_ty().cloned().unwrap_or(Ty::Unknown);
                }
                if let Some(s) = self.pkg.structs.get(&id.name) {
                    return Ty::Struct {
                        name: s.name.clone(),
                        targs: Vec::new(),
                        kind: s.kind,
                    };
                }
                self.diags.push(Diagnostic::new(
                    "R001",
                    id.span,
                    format!("unresolved struct '{}'", id.name),
                ));
                Ty::Unknown
            }
            ExprKind::Bracket { base, args } => self.check_bracket(base, args, span),
            _ => Ty::Unknown,
        }
    }

    fn bind_pattern(
        &mut self,
        pat: &Pattern,
        ty: &Ty,
        is_ghost: bool,
        borrow_root: Option<String>,
    ) {
        for atom in &pat.atoms {
            match atom {
                PatAtom::Wildcard(_) | PatAtom::Lit(_) | PatAtom::Range { .. } => {}
                PatAtom::Path { path, .. } => {
                    if let Some(id) = path.as_single() {
                        let lin = if ty.is_linear() {
                            LinState::Owned
                        } else {
                            LinState::NonLinear
                        };
                        self.declare_var(
                            id,
                            LocalVar {
                                ty: ty.clone(),
                                mutable: false,
                                is_ghost,
                                mode: Mode::In,
                                lin,
                                borrow_root: borrow_root.clone(),
                                decl_span: id.span,
                            },
                        );
                    }
                }
                PatAtom::DotVariant { name, payload, .. } => {
                    if let Some(p) = payload {
                        let inner_ty = match ty {
                            Ty::Option(inner) if name.name == "Some" => inner.as_ref().clone(),
                            Ty::ErrorUnion { ok, .. } if name.name == "Ok" => ok.as_ref().clone(),
                            Ty::ErrorUnion { err, .. } if name.name == "Err" => {
                                err.as_ref().clone()
                            }
                            Ty::Enum { name: en, .. } => self
                                .pkg
                                .enums
                                .get(en)
                                .and_then(|e| e.variants.iter().find(|v| v.name == name.name))
                                .and_then(|v| v.payload.clone())
                                .unwrap_or(Ty::Unknown),
                            _ => Ty::Unknown,
                        };
                        self.bind_pattern(p, &inner_ty, is_ghost, None);
                    }
                }
                PatAtom::TupleVariant { payload, .. } => {
                    self.bind_pattern(payload, &Ty::Unknown, is_ghost, None);
                }
                PatAtom::Struct { path, fields, .. } => {
                    let sname = path.dotted();
                    if let Some(s) = self.pkg.structs.get(&sname).cloned() {
                        for fp in fields {
                            let fty = s
                                .fields
                                .iter()
                                .find(|f| f.name == fp.name.name)
                                .map(|f| f.ty.clone())
                                .unwrap_or(Ty::Unknown);
                            if let Some(sub) = &fp.pat {
                                self.bind_pattern(sub, &fty, is_ghost, None);
                            } else {
                                self.declare_var(
                                    &fp.name,
                                    LocalVar {
                                        ty: fty,
                                        mutable: false,
                                        is_ghost,
                                        mode: Mode::In,
                                        lin: LinState::NonLinear,
                                        borrow_root: None,
                                        decl_span: fp.name.span,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn expr_as_ty(&mut self, expr: &Expr) -> Ty {
        match &expr.kind {
            ExprKind::Ident(id) => {
                if let Some(p) = parse_prim_ty(&id.name) {
                    return p;
                }
                if let Some(s) = self.pkg.structs.get(&id.name) {
                    return Ty::Struct {
                        name: s.name.clone(),
                        targs: Vec::new(),
                        kind: s.kind,
                    };
                }
                if let Some(e) = self.pkg.enums.get(&id.name) {
                    return Ty::Enum {
                        name: e.name.clone(),
                        targs: Vec::new(),
                    };
                }
                if let Some(t) = self.pkg.types.get(&id.name) {
                    return if t.refinement.is_some() {
                        Ty::Refinement {
                            name: t.name.clone(),
                            base: Box::new(t.base_ty.clone()),
                            targs: Vec::new(),
                        }
                    } else {
                        t.base_ty.clone()
                    };
                }
                if self.tparams.contains(&id.name) {
                    return Ty::TypeParam(id.name.clone());
                }
                Ty::Unknown
            }
            ExprKind::Bracket { base, args } => self.check_bracket(base, args, expr.span),
            _ => Ty::Unknown,
        }
    }

    fn self_ty(&self) -> Option<&Ty> {
        self.func
            .params
            .first()
            .filter(|p| p.name == "self")
            .map(|p| &p.ty)
    }

    fn record_call(&mut self, callee: &str) {
        if self.func.kind == FnKind::Normal && !self.in_spec {
            self.summary
                .call_graph
                .entry(self.func.key.clone())
                .or_default()
                .insert(callee.to_string());
        }
    }

    fn expr_is_ghost(&self, expr: &Expr) -> bool {
        self.find_ghost_or_spec_form(expr).is_some()
    }

    fn find_ghost_or_spec_form(&self, expr: &Expr) -> Option<Span> {
        match &expr.kind {
            ExprKind::Quant { .. } | ExprKind::Reduce { .. } => Some(expr.span),
            ExprKind::Ident(id) => {
                if self.vars.get(&id.name).is_some_and(|v| v.is_ghost) {
                    Some(id.span)
                } else {
                    None
                }
            }
            ExprKind::Field { base, field } => {
                if let Some(s) = self.find_ghost_or_spec_form(base) {
                    return Some(s);
                }
                // Check ghost struct fields.
                if let ExprKind::Ident(id) = &base.kind {
                    if let Some(v) = self.vars.get(&id.name) {
                        if let Ty::Struct { name, .. } = &v.ty {
                            if self
                                .pkg
                                .structs
                                .get(name)
                                .is_some_and(|s| s.fields.iter().any(|f| f.name == field.name && f.is_ghost))
                            {
                                return Some(field.span);
                            }
                        }
                    }
                }
                None
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(id) = &callee.kind {
                    if self
                        .pkg
                        .lookup_fn(&id.name)
                        .is_some_and(|f| f.kind == FnKind::Ghost)
                    {
                        return Some(expr.span);
                    }
                }
                if let Some(s) = self.find_ghost_or_spec_form(callee) {
                    return Some(s);
                }
                for a in args {
                    if let Some(s) = self.find_ghost_or_spec_form(&a.expr) {
                        return Some(s);
                    }
                }
                None
            }
            ExprKind::Binary { left, right, .. } => self
                .find_ghost_or_spec_form(left)
                .or_else(|| self.find_ghost_or_spec_form(right)),
            ExprKind::Unary { expr: e, .. } | ExprKind::Paren(e) => {
                self.find_ghost_or_spec_form(e)
            }
            ExprKind::Bracket { base, args } => {
                if let Some(s) = self.find_ghost_or_spec_form(base) {
                    return Some(s);
                }
                for a in args {
                    if let IndexArg::Expr(e) = a {
                        if let Some(s) = self.find_ghost_or_spec_form(e) {
                            return Some(s);
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn extract_borrow_root(&self, expr: &Expr) -> Option<String> {
        match &expr.kind {
            ExprKind::Bracket {
                base,
                args,
            } if args.len() == 1 && matches!(args[0], IndexArg::Range { .. }) => {
                place_root_name(base)
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(id) = &callee.kind {
                    if let Some(f) = self.pkg.lookup_fn(&id.name) {
                        if let Some(orig) = &f.ret.origin {
                            if let Some(pos) = f.params.iter().position(|p| &p.name == orig) {
                                return args.get(pos).and_then(|a| place_root_name(&a.expr));
                            }
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn is_borrowed_local(&self, expr: &Expr) -> bool {
        if let ExprKind::Ident(id) = &expr.kind {
            return self
                .vars
                .get(&id.name)
                .is_some_and(|v| v.borrow_root.is_some());
        }
        false
    }
}

/// Check executable call-graph acyclicity & transitive `may_call_witness` ban (K020, §4.6).
fn check_call_graph_and_witness(pkg: &Package, summary: &mut CheckSummary, diags: &mut DiagBag) {
    // Transitive closure of `may_call_witness`.
    let mut changed = true;
    while changed {
        changed = false;
        for (caller, callees) in &summary.call_graph {
            if !summary.may_call_witness.contains(caller)
                && callees.iter().any(|c| summary.may_call_witness.contains(c))
            {
                summary.may_call_witness.insert(caller.clone());
                changed = true;
            }
        }
    }

    // K020: trait impl method with `may_call_witness`.
    for f in &pkg.funcs {
        if f.is_trait_impl && summary.may_call_witness.contains(&f.key) {
            diags.push(Diagnostic::new(
                "K020",
                f.span,
                format!(
                    "trait impl method '{}' transitively calls a generic trait witness (K020)",
                    f.key
                ),
            ));
        }
    }

    // Direct executable recursion cycle check (K020).
    let mut visited = BTreeSet::new();
    let mut active = BTreeSet::new();
    for f in &pkg.funcs {
        if f.kind != FnKind::Normal {
            continue;
        }
        if has_exec_cycle(&f.key, &summary.call_graph, &mut visited, &mut active) {
            diags.push(Diagnostic::new(
                "K020",
                f.span,
                format!("executable recursion cycle detected involving '{}'", f.key),
            ));
        }
    }
}

fn has_exec_cycle(
    node: &str,
    graph: &BTreeMap<String, BTreeSet<String>>,
    visited: &mut BTreeSet<String>,
    active: &mut BTreeSet<String>,
) -> bool {
    if active.contains(node) {
        return true;
    }
    if !visited.insert(node.to_string()) {
        return false;
    }
    active.insert(node.to_string());
    if let Some(nexts) = graph.get(node) {
        for n in nexts {
            if has_exec_cycle(n, graph, visited, active) {
                active.remove(node);
                return true;
            }
        }
    }
    active.remove(node);
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathSeg {
    Field(String),
    IndexLit(i128),
    IndexDyn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlacePath {
    root: String,
    segs: Vec<PathSeg>,
}

impl PlacePath {
    fn from_dotted(s: &str) -> Self {
        let mut parts = s.split('.');
        let root = parts.next().unwrap_or("").to_string();
        let segs = parts.map(|p| PathSeg::Field(p.to_string())).collect();
        Self { root, segs }
    }

    fn display(&self) -> String {
        let mut s = self.root.clone();
        for seg in &self.segs {
            match seg {
                PathSeg::Field(f) => {
                    s.push('.');
                    s.push_str(f);
                }
                PathSeg::IndexLit(n) => s.push_str(&format!("[{n}]")),
                PathSeg::IndexDyn => s.push_str("[*]"),
            }
        }
        s
    }
}

fn extract_place_path(expr: &Expr) -> Option<PlacePath> {
    match &expr.kind {
        ExprKind::Ident(id) => Some(PlacePath {
            root: id.name.clone(),
            segs: Vec::new(),
        }),
        ExprKind::Field { base, field } => {
            let mut p = extract_place_path(base)?;
            p.segs.push(PathSeg::Field(field.name.clone()));
            Some(p)
        }
        ExprKind::Bracket { base, args } if args.len() == 1 => {
            let mut p = extract_place_path(base)?;
            match &args[0] {
                IndexArg::Expr(Expr {
                    kind: ExprKind::Lit(Literal::Int(v, _)),
                    ..
                }) => p.segs.push(PathSeg::IndexLit(*v as i128)),
                _ => p.segs.push(PathSeg::IndexDyn),
            }
            Some(p)
        }
        _ => None,
    }
}

/// Static path overlap rule (§5.3): disjoint fields and distinct literal indices do not overlap.
fn paths_overlap(a: &PlacePath, b: &PlacePath) -> bool {
    if a.root != b.root {
        return false;
    }
    for (s1, s2) in a.segs.iter().zip(b.segs.iter()) {
        match (s1, s2) {
            (PathSeg::Field(f1), PathSeg::Field(f2)) if f1 != f2 => return false,
            (PathSeg::IndexLit(i1), PathSeg::IndexLit(i2)) if i1 != i2 => return false,
            _ => {}
        }
    }
    true
}

fn place_root_name(expr: &Expr) -> Option<String> {
    extract_place_path(expr).map(|p| p.root)
}

fn expr_receiver_root(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Call { callee, .. } => match &callee.kind {
            ExprKind::Field { base, .. } => place_root_name(base),
            _ => None,
        },
        _ => place_root_name(expr),
    }
}

fn collect_taken_idents(expr: &Expr, out: &mut Vec<(String, Span)>) {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            collect_taken_idents(callee, out);
            for a in args {
                if a.mode == Mode::Take {
                    if let ExprKind::Ident(id) = &a.expr.kind {
                        out.push((id.name.clone(), id.span));
                    }
                }
                collect_taken_idents(&a.expr, out);
            }
        }
        ExprKind::Field { base, .. } => collect_taken_idents(base, out),
        _ => {}
    }
}

fn is_pattern_refutable(pat: &Pattern) -> bool {
    if pat.atoms.len() > 1 {
        return true;
    }
    match pat.atoms.first() {
        Some(PatAtom::Wildcard(_)) => false,
        Some(PatAtom::Path { path, .. }) => path.segments.len() > 1,
        Some(PatAtom::Struct { fields, .. }) => fields
            .iter()
            .any(|f| f.pat.as_ref().is_some_and(is_pattern_refutable)),
        _ => true,
    }
}

fn expr_mentions_float(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Lit(Literal::Float(_, _)) => true,
        ExprKind::Paren(e) | ExprKind::Unary { expr: e, .. } => expr_mentions_float(e),
        ExprKind::Binary { left, right, .. } => {
            expr_mentions_float(left) || expr_mentions_float(right)
        }
        ExprKind::Call { callee, args } => {
            expr_mentions_float(callee) || args.iter().any(|a| expr_mentions_float(&a.expr))
        }
        ExprKind::Field { base, .. } => expr_mentions_float(base),
        ExprKind::Quant { range, body, .. } | ExprKind::Reduce { range, body, .. } => {
            expr_mentions_float(&range.lo)
                || expr_mentions_float(&range.hi)
                || expr_mentions_float(body)
        }
        _ => false,
    }
}

fn parse_prim_ty(name: &str) -> Option<Ty> {
    Some(match name {
        "bool" => Ty::Bool,
        "u8" => Ty::U8,
        "u16" => Ty::U16,
        "u32" => Ty::U32,
        "u64" => Ty::U64,
        "usize" => Ty::Usize,
        "i8" => Ty::I8,
        "i16" => Ty::I16,
        "i32" => Ty::I32,
        "i64" => Ty::I64,
        "f32" => Ty::F32,
        "f64" => Ty::F64,
        "int" => Ty::Int,
        "str" => Ty::Str,
        "void" => Ty::Void,
        _ => return None,
    })
}

fn concretize_lit_ty(ty: &Ty) -> Ty {
    match ty {
        Ty::IntLit => Ty::I64,
        Ty::FloatLit => Ty::F64,
        other => other.clone(),
    }
}

fn types_compatible_read(_pkg: &Package, actual: &Ty, expected: &Ty) -> bool {
    if actual == expected || *actual == Ty::Unknown || *expected == Ty::Unknown || *actual == Ty::Never
    {
        return true;
    }
    if *actual == Ty::IntLit && expected.is_int() {
        return true;
    }
    if *actual == Ty::FloatLit && expected.is_float() {
        return true;
    }
    // §4.4: nominal refinement `R` may be read as its base `T`.
    if actual.unrefine() == expected.unrefine() {
        return true;
    }
    match (actual, expected) {
        (Ty::Struct { name: a, .. }, Ty::Struct { name: b, .. }) => a == b,
        (Ty::Enum { name: a, .. }, Ty::Enum { name: b, .. }) => a == b,
        (Ty::Option(a), Ty::Option(b)) => types_compatible_read(_pkg, a, b),
        (Ty::Slice(a), Ty::Slice(b)) => types_compatible_read(_pkg, a, b),
        (Ty::Array { elem: a, .. }, Ty::Array { elem: b, .. }) => {
            types_compatible_read(_pkg, a, b)
        }
        _ => false,
    }
}

/// R83: check that all value-index expressions inside a `TypeExpr` only reference
/// strictly prior bindings in the telescope (T061) and never mention floats (T090).
fn check_type_expr_dep_scope(
    pkg: &Package,
    te: &TypeExpr,
    prior_bindings: &BTreeSet<String>,
    val_tparams: &BTreeSet<String>,
    allow_self_prior_field: bool,
    ctx: &str,
    diags: &mut DiagBag,
) {
    match te {
        TypeExpr::Nom(nom) => {
            let name = nom.path.dotted();
            let target_tparams = pkg
                .structs
                .get(&name)
                .map(|s| s.tparams.as_slice())
                .or_else(|| pkg.enums.get(&name).map(|e| e.tparams.as_slice()))
                .or_else(|| pkg.types.get(&name).map(|t| t.tparams.as_slice()));
            for (idx, arg) in nom.args.iter().enumerate() {
                let is_val_param = target_tparams
                    .and_then(|tps| tps.get(idx))
                    .is_some_and(|tp| tp.is_const || tp.is_ghost_index);
                match arg {
                    TypeArg::ConstExpr(e) => {
                        if expr_mentions_float(e) {
                            diags.push(Diagnostic::new(
                                "T090",
                                e.span,
                                format!("floating-point values are forbidden in dependent type index of {ctx}"),
                            ));
                        }
                        check_dep_expr_scope(
                            e,
                            prior_bindings,
                            val_tparams,
                            allow_self_prior_field,
                            ctx,
                            diags,
                        );
                    }
                    TypeArg::Type(inner) => {
                        if is_val_param {
                            if let TypeExpr::Nom(n) = inner {
                                if n.args.is_empty() {
                                    let first = &n.path.segments[0];
                                    if allow_self_prior_field && first.name == "self" {
                                        if let Some(fld) = n.path.segments.get(1) {
                                            if !prior_bindings.contains(&fld.name) {
                                                diags.push(Diagnostic::new(
                                                    "T061",
                                                    fld.span,
                                                    format!(
                                                        "dependent index in {ctx} references 'self.{}' before its declaration",
                                                        fld.name
                                                    ),
                                                ));
                                            }
                                        }
                                    } else if !prior_bindings.contains(&first.name)
                                        && !val_tparams.contains(&first.name)
                                    {
                                        diags.push(Diagnostic::new(
                                            "T061",
                                            first.span,
                                            format!(
                                                "dependent index in {ctx} references '{}', which is not a prior binding or value parameter",
                                                first.name
                                            ),
                                        ));
                                    }
                                    continue;
                                }
                            }
                        }
                        check_type_expr_dep_scope(
                            pkg,
                            inner,
                            prior_bindings,
                            val_tparams,
                            allow_self_prior_field,
                            ctx,
                            diags,
                        );
                    }
                    TypeArg::IntLit(..) | TypeArg::CharLit(..) | TypeArg::BoolLit(..) => {}
                }
            }
        }
        TypeExpr::Option { inner, .. } | TypeExpr::Slice { elem: inner, .. } => {
            check_type_expr_dep_scope(
                pkg,
                inner,
                prior_bindings,
                val_tparams,
                allow_self_prior_field,
                ctx,
                diags,
            );
        }
        TypeExpr::Array { elem, .. } => {
            check_type_expr_dep_scope(
                pkg,
                elem,
                prior_bindings,
                val_tparams,
                allow_self_prior_field,
                ctx,
                diags,
            );
        }
        TypeExpr::ErrorUnion { ok, err, .. } => {
            check_type_expr_dep_scope(
                pkg,
                ok,
                prior_bindings,
                val_tparams,
                allow_self_prior_field,
                ctx,
                diags,
            );
            check_type_expr_dep_scope(
                pkg,
                err,
                prior_bindings,
                val_tparams,
                allow_self_prior_field,
                ctx,
                diags,
            );
        }
    }
}

fn check_dep_expr_scope(
    expr: &Expr,
    allowed_locals: &BTreeSet<String>,
    val_tparams: &BTreeSet<String>,
    allow_self_prior_field: bool,
    ctx: &str,
    diags: &mut DiagBag,
) {
    match &expr.kind {
        ExprKind::Ident(id) => {
            if !allowed_locals.contains(&id.name)
                && !val_tparams.contains(&id.name)
                && !(allow_self_prior_field && id.name == "self")
                && !matches!(id.name.as_str(), "true" | "false" | "usize" | "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64" | "int")
            {
                diags.push(Diagnostic::new(
                    "T061",
                    id.span,
                    format!(
                        "dependent predicate/index in {ctx} references '{}', which is not in scope at this point in the telescope",
                        id.name
                    ),
                ));
            }
        }
        ExprKind::Field { base, field } => {
            if allow_self_prior_field {
                if let ExprKind::Ident(id) = &base.kind {
                    if id.name == "self" {
                        if !allowed_locals.contains(&field.name) {
                            diags.push(Diagnostic::new(
                                "T061",
                                field.span,
                                format!(
                                    "dependent predicate/index in {ctx} references 'self.{}' before its declaration",
                                    field.name
                                ),
                            ));
                        }
                        return;
                    }
                }
            }
            check_dep_expr_scope(
                base,
                allowed_locals,
                val_tparams,
                allow_self_prior_field,
                ctx,
                diags,
            );
        }
        ExprKind::Binary { left, right, .. } => {
            check_dep_expr_scope(left, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
            check_dep_expr_scope(right, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
        }
        ExprKind::Unary { expr: inner, .. } | ExprKind::Paren(inner) => {
            check_dep_expr_scope(inner, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
        }
        ExprKind::Bracket { base, args } => {
            check_dep_expr_scope(base, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
            for a in args {
                match a {
                    IndexArg::Expr(e) => check_dep_expr_scope(e, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags),
                    IndexArg::Range { lo, hi, .. } => {
                        if let Some(l) = lo {
                            check_dep_expr_scope(l, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
                        }
                        if let Some(h) = hi {
                            check_dep_expr_scope(h, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
                        }
                    }
                }
            }
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { base, .. } = &callee.kind {
                check_dep_expr_scope(base, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
            }
            for a in args {
                check_dep_expr_scope(&a.expr, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
            }
        }
        ExprKind::Quant { var, range, body, .. } => {
            check_dep_expr_scope(&range.lo, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
            check_dep_expr_scope(&range.hi, allowed_locals, val_tparams, allow_self_prior_field, ctx, diags);
            let mut inner_allowed = allowed_locals.clone();
            inner_allowed.insert(var.name.clone());
            check_dep_expr_scope(body, &inner_allowed, val_tparams, allow_self_prior_field, ctx, diags);
        }
        _ => {}
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use bl_diag::FileId;
    use bl_parser::{parse_file, ParseOptions};
    use std::path::Path;

    fn check_src(src: &str) -> Vec<Diagnostic> {
        let mut diags = DiagBag::new();
        let file = parse_file(src, FileId(0), ParseOptions::default()).unwrap();
        let pkg = resolve_package("test", vec![(FileId(0), file)], false, &mut diags);
        let _ = check_package(&pkg, &mut diags);
        diags.into_vec()
    }

    #[test]
    fn all_three_unmodified_showcases_pass_tier0() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        for rel in [
            "examples/ringbuf/ringbuf.bl",
            "examples/ledger/ledger.bl",
            "examples/frame_parser/frame_parser.bl",
        ] {
            let src = std::fs::read_to_string(root.join(rel)).unwrap();
            let ds = check_src(&src);
            assert!(ds.is_empty(), "{rel} failed Tier 0: {ds:?}");
        }
    }

    #[test]
    fn tier0_mutants_m06_m10_m11_m22_m23_fail_with_exact_code() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        let ringbuf = std::fs::read_to_string(root.join("examples/ringbuf/ringbuf.bl")).unwrap();
        let ledger = std::fs::read_to_string(root.join("examples/ledger/ledger.bl")).unwrap();
        let parser = std::fs::read_to_string(root.join("examples/frame_parser/frame_parser.bl")).unwrap();

        // M06: RingBuf[u32, 4] -> RingBuf[u32, 0] => C010
        let m06 = ringbuf.replace("RingBuf[u32, 4]", "RingBuf[u32, 0]");
        let d06 = check_src(&m06);
        assert_eq!(d06.first().map(|d| d.code.as_str()), Some("C010"), "{d06:?}");

        // M10: ExecErr drops ..TransferErr => T080
        let m10 = ledger.replace(
            "pub enum ExecErr { ..TransferErr, JournalFull }",
            "pub enum ExecErr { JournalFull }",
        );
        let d10 = check_src(&m10);
        assert_eq!(d10.first().map(|d| d.code.as_str()), Some("T080"), "{d10:?}");

        // M11: take g: Grant -> g: Grant => K031
        let m11 = ledger.replace("take g: Grant", "g: Grant");
        let d11 = check_src(&m11);
        assert_eq!(d11.first().map(|d| d.code.as_str()), Some("K031"), "{d11:?}");

        // M22: decreases src.len - at -> decreases @count(j in at..src.len: true) => G005
        let m22 = parser.replace(
            "decreases src.len - at",
            "decreases @count(j in at..src.len: true)",
        );
        let d22 = check_src(&m22);
        assert_eq!(d22.first().map(|d| d.code.as_str()), Some("G005"), "{d22:?}");

        // M23: add pub fn hi_mut(inout self) -> inout usize from self on Span => O003
        let m23 = format!(
            "{parser}\nimpl Span {{\n    pub fn hi_mut(inout self) -> inout usize from self {{\n        self.hi\n    }}\n}}\n"
        );
        let d23 = check_src(&m23);
        assert_eq!(d23.first().map(|d| d.code.as_str()), Some("O003"), "{d23:?}");
    }

    #[test]
    fn enforces_refinement_definedness_t060_and_exclusivity_o001_and_spsc_k012() {
        let t060 = check_src("pub type Bad = u32 where 1 / self > 0;\n");
        assert_eq!(t060[0].code, "T060");

        let ok_ref = check_src("pub type Good = u32 where self != 0 && 100 / self > 1;\n");
        assert!(ok_ref.is_empty(), "{ok_ref:?}");

        let o001 = check_src("fn f(inout a: u32, b: u32) {}\nfn g() { var x: u32 = 1; f(inout x, x); }\n");
        assert_eq!(o001[0].code, "O001");

        let k012 = check_src("linear struct Tok { x: u32 }\nfn f(cap alloc: Alloc) { let _ = Spsc[Tok, 8].open(cap alloc); }\n");
        assert_eq!(k012[0].code, "K012");
    }
}
