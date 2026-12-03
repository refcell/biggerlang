use bl_ast::*;
use bl_diag::Span;
use bl_hir::*;
use std::collections::{BTreeMap, BTreeSet};

/// Stable identifier for an individual runtime/verification check in Checked MIR (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CheckId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckKind {
    ArithOverflow,
    Bounds,
    ShiftRange,
    DivZero,
    ExactCast,
    Expect,
    LoopFuel,
    Assert,
}

#[derive(Debug, Clone)]
pub struct MirCheck {
    pub id: CheckId,
    pub fn_key: String,
    pub kind: CheckKind,
    pub span: Span,
    pub description: String,
}

/// Certification table emitted by `bl-verify` and consumed by `bl-codegen --release --verified`.
/// Uncertified checks MUST remain active in generated code (§6.6, §8.3).
#[derive(Debug, Clone, Default)]
pub struct MirCert {
    pub certified_checks: BTreeSet<CheckId>,
    pub certified_fns: BTreeSet<String>,
    pub total_vcs: usize,
    pub proved_vcs: usize,
}

impl MirCert {
    pub fn is_check_certified(&self, id: CheckId) -> bool {
        self.certified_checks.contains(&id)
    }

    pub fn is_all_proved(&self) -> bool {
        self.total_vcs == self.proved_vcs
    }
}

#[derive(Debug, Clone)]
pub struct MirProgram {
    pub pkg: Package,
    pub checks: Vec<MirCheck>,
    pub check_by_span: BTreeMap<(u32, u32, CheckKind), CheckId>,
}

impl MirProgram {
    pub fn check_id_at(&self, span: Span, kind: CheckKind) -> Option<CheckId> {
        self.check_by_span
            .get(&(span.start, span.end, kind))
            .copied()
    }
}

/// Lower a resolved & Tier-0 checked `Package` into Checked MIR with explicit `CheckId`s.
pub fn lower_package(pkg: &Package) -> MirProgram {
    let mut checks = Vec::new();
    let mut check_by_span = BTreeMap::new();
    let mut next_id = 0u32;

    for f in &pkg.funcs {
        if f.kind == FnKind::Ghost {
            continue;
        }
        if let Some(body) = &f.body {
            collect_block_checks(&f.key, body, &mut next_id, &mut checks, &mut check_by_span);
        }
    }

    MirProgram {
        pkg: pkg.clone(),
        checks,
        check_by_span,
    }
}

fn push_check(
    fn_key: &str,
    kind: CheckKind,
    span: Span,
    desc: impl Into<String>,
    next_id: &mut u32,
    checks: &mut Vec<MirCheck>,
    by_span: &mut BTreeMap<(u32, u32, CheckKind), CheckId>,
) {
    let id = CheckId(*next_id);
    *next_id += 1;
    by_span.insert((span.start, span.end, kind), id);
    checks.push(MirCheck {
        id,
        fn_key: fn_key.to_string(),
        kind,
        span,
        description: desc.into(),
    });
}

fn collect_block_checks(
    fn_key: &str,
    block: &Block,
    next_id: &mut u32,
    checks: &mut Vec<MirCheck>,
    by_span: &mut BTreeMap<(u32, u32, CheckKind), CheckId>,
) {
    for st in &block.stmts {
        collect_stmt_checks(fn_key, st, next_id, checks, by_span);
    }
    if let Some(t) = &block.tail {
        collect_expr_checks(fn_key, t, next_id, checks, by_span);
    }
}

fn collect_stmt_checks(
    fn_key: &str,
    st: &Stmt,
    next_id: &mut u32,
    checks: &mut Vec<MirCheck>,
    by_span: &mut BTreeMap<(u32, u32, CheckKind), CheckId>,
) {
    match st {
        Stmt::Let {
            is_ghost,
            init,
            else_block,
            ..
        } if !is_ghost => {
            collect_expr_checks(fn_key, init, next_id, checks, by_span);
            if let Some(eb) = else_block {
                collect_block_checks(fn_key, eb, next_id, checks, by_span);
            }
        }
        Stmt::Var { is_ghost, init, .. } if !is_ghost => {
            collect_expr_checks(fn_key, init, next_id, checks, by_span);
        }
        Stmt::Assign {
            target,
            op,
            value,
            span,
        } => {
            collect_expr_checks(fn_key, target, next_id, checks, by_span);
            collect_expr_checks(fn_key, value, next_id, checks, by_span);
            if matches!(op, AssignOp::AddAssign | AssignOp::SubAssign | AssignOp::MulAssign) {
                push_check(
                    fn_key,
                    CheckKind::ArithOverflow,
                    *span,
                    "checked compound assignment",
                    next_id,
                    checks,
                    by_span,
                );
            }
        }
        Stmt::Expr { expr, .. } => collect_expr_checks(fn_key, expr, next_id, checks, by_span),
        Stmt::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            collect_expr_checks(fn_key, cond, next_id, checks, by_span);
            collect_block_checks(fn_key, then_block, next_id, checks, by_span);
            if let Some(eb) = else_branch {
                match eb {
                    StmtElse::Block(b) => collect_block_checks(fn_key, b, next_id, checks, by_span),
                    StmtElse::If(s) => collect_stmt_checks(fn_key, s, next_id, checks, by_span),
                }
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_checks(fn_key, scrutinee, next_id, checks, by_span);
            for a in arms {
                if let Some(g) = &a.guard {
                    collect_expr_checks(fn_key, g, next_id, checks, by_span);
                }
                match &a.body {
                    ArmBody::Block(b) => collect_block_checks(fn_key, b, next_id, checks, by_span),
                    ArmBody::Expr(e) => collect_expr_checks(fn_key, e, next_id, checks, by_span),
                    ArmBody::Jump(_) => {}
                }
            }
        }
        Stmt::While {
            cond, body, span, ..
        } => {
            collect_expr_checks(fn_key, cond, next_id, checks, by_span);
            push_check(
                fn_key,
                CheckKind::LoopFuel,
                *span,
                "while loop fuel bound",
                next_id,
                checks,
                by_span,
            );
            collect_block_checks(fn_key, body, next_id, checks, by_span);
        }
        Stmt::For {
            iter_lo,
            iter_hi,
            body,
            ..
        } => {
            collect_expr_checks(fn_key, iter_lo, next_id, checks, by_span);
            if let Some((hi, _)) = iter_hi {
                collect_expr_checks(fn_key, hi, next_id, checks, by_span);
            }
            collect_block_checks(fn_key, body, next_id, checks, by_span);
        }
        Stmt::Block(b) | Stmt::With { body: b, .. } => {
            collect_block_checks(fn_key, b, next_id, checks, by_span)
        }
        Stmt::Scope { join_block, .. } => {
            collect_block_checks(fn_key, join_block, next_id, checks, by_span)
        }
        Stmt::Return(Some(e), _) | Stmt::Fail(e, _) => {
            collect_expr_checks(fn_key, e, next_id, checks, by_span);
        }
        Stmt::Assert(e, span) => {
            push_check(
                fn_key,
                CheckKind::Assert,
                *span,
                "runtime assert",
                next_id,
                checks,
                by_span,
            );
            collect_expr_checks(fn_key, e, next_id, checks, by_span);
        }
        _ => {}
    }
}

fn collect_expr_checks(
    fn_key: &str,
    expr: &Expr,
    next_id: &mut u32,
    checks: &mut Vec<MirCheck>,
    by_span: &mut BTreeMap<(u32, u32, CheckKind), CheckId>,
) {
    match &expr.kind {
        ExprKind::Paren(e) | ExprKind::Unary { expr: e, .. } => {
            collect_expr_checks(fn_key, e, next_id, checks, by_span);
        }
        ExprKind::Binary { op, left, right } => {
            collect_expr_checks(fn_key, left, next_id, checks, by_span);
            collect_expr_checks(fn_key, right, next_id, checks, by_span);
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul => push_check(
                    fn_key,
                    CheckKind::ArithOverflow,
                    expr.span,
                    "checked arithmetic",
                    next_id,
                    checks,
                    by_span,
                ),
                BinOp::Div | BinOp::Rem => push_check(
                    fn_key,
                    CheckKind::DivZero,
                    expr.span,
                    "checked division/remainder",
                    next_id,
                    checks,
                    by_span,
                ),
                BinOp::Shl | BinOp::Shr => push_check(
                    fn_key,
                    CheckKind::ShiftRange,
                    expr.span,
                    "checked shift width",
                    next_id,
                    checks,
                    by_span,
                ),
                _ => {}
            }
        }
        ExprKind::Bracket { base, args } => {
            collect_expr_checks(fn_key, base, next_id, checks, by_span);
            for a in args {
                match a {
                    IndexArg::Expr(e) => collect_expr_checks(fn_key, e, next_id, checks, by_span),
                    IndexArg::Range { lo, hi, .. } => {
                        if let Some(l) = lo {
                            collect_expr_checks(fn_key, l, next_id, checks, by_span);
                        }
                        if let Some(h) = hi {
                            collect_expr_checks(fn_key, h, next_id, checks, by_span);
                        }
                    }
                }
            }
            push_check(
                fn_key,
                CheckKind::Bounds,
                expr.span,
                "checked index/slice bounds",
                next_id,
                checks,
                by_span,
            );
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Field { base, field } = &callee.kind {
                if field.name == "expect" {
                    push_check(
                        fn_key,
                        CheckKind::Expect,
                        expr.span,
                        "checked .expect()",
                        next_id,
                        checks,
                        by_span,
                    );
                } else if field.name == "exact" {
                    push_check(
                        fn_key,
                        CheckKind::ExactCast,
                        expr.span,
                        "checked .exact() conversion",
                        next_id,
                        checks,
                        by_span,
                    );
                }
                collect_expr_checks(fn_key, base, next_id, checks, by_span);
            } else {
                collect_expr_checks(fn_key, callee, next_id, checks, by_span);
            }
            for a in args {
                collect_expr_checks(fn_key, &a.expr, next_id, checks, by_span);
            }
        }
        ExprKind::Field { base, .. } => collect_expr_checks(fn_key, base, next_id, checks, by_span),
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                if let Some(v) = &f.value {
                    collect_expr_checks(fn_key, v, next_id, checks, by_span);
                }
            }
        }
        ExprKind::ArrayList(es) => {
            for e in es {
                collect_expr_checks(fn_key, e, next_id, checks, by_span);
            }
        }
        ExprKind::ArrayRepeat { elem, len } => {
            collect_expr_checks(fn_key, elem, next_id, checks, by_span);
            collect_expr_checks(fn_key, len, next_id, checks, by_span);
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_expr_checks(fn_key, cond, next_id, checks, by_span);
            collect_block_checks(fn_key, then_block, next_id, checks, by_span);
            match else_branch.as_ref() {
                ElseBranch::Block(b) => collect_block_checks(fn_key, b, next_id, checks, by_span),
                ElseBranch::If(e) => collect_expr_checks(fn_key, e, next_id, checks, by_span),
            }
        }
        _ => {}
    }
}

/// Runtime value for the checked MIR interpreter (used by `bl test` & `bl test --sim`).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Void,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    Array(Vec<Value>),
    Struct {
        name: String,
        fields: BTreeMap<String, Value>,
    },
    Enum {
        variant: String,
        payload: Option<Box<Value>>,
    },
    Option(Option<Box<Value>>),
    Ok(Box<Value>),
    Err(Box<Value>),
}

#[derive(Debug, Clone)]
pub enum Control {
    Normal(Value),
    Return(Value),
    Fail(Value),
    Break,
    Continue,
    Trap(String),
}

pub struct Interpreter<'a> {
    pub pkg: &'a Package,
    pub steps: u64,
    pub max_steps: u64,
}

impl<'a> Interpreter<'a> {
    pub fn new(pkg: &'a Package) -> Self {
        Self {
            pkg,
            steps: 0,
            max_steps: 10_000_000,
        }
    }

    pub fn run_test(&mut self, fn_key: &str) -> Result<Value, String> {
        let f = self
            .pkg
            .lookup_fn(fn_key)
            .ok_or_else(|| format!("test function '{fn_key}' not found"))?
            .clone();
        self.call_fn(&f, &BTreeMap::new(), Vec::new())
    }

    pub fn call_fn(
        &mut self,
        f: &FnInfo,
        const_env: &BTreeMap<String, i128>,
        args: Vec<Value>,
    ) -> Result<Value, String> {
        let body = f
            .body
            .as_ref()
            .ok_or_else(|| format!("function '{}' has no body", f.key))?;
        let mut env: BTreeMap<String, Value> = BTreeMap::new();
        for (k, v) in const_env {
            env.insert(k.clone(), Value::Int(*v));
        }
        for (name, c) in &self.pkg.consts {
            if let ConstVal::Int(v) = c.val {
                env.insert(name.clone(), Value::Int(v));
            }
        }
        for (p, v) in f.params.iter().zip(args.into_iter()) {
            env.insert(p.name.clone(), v);
        }
        let is_err_union = matches!(f.ret.ty, Ty::ErrorUnion { .. });
        match self.eval_block(body, &mut env, const_env) {
            Control::Normal(v) | Control::Return(v) => {
                if is_err_union {
                    Ok(Value::Ok(Box::new(v)))
                } else {
                    Ok(v)
                }
            }
            Control::Fail(e) => Ok(Value::Err(Box::new(e))),
            Control::Trap(msg) => Err(msg),
            Control::Break | Control::Continue => Err("unexpected break/continue".into()),
        }
    }

    fn eval_block(
        &mut self,
        block: &Block,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Control {
        let mut last = Value::Void;
        for st in &block.stmts {
            self.steps += 1;
            if self.steps > self.max_steps {
                return Control::Trap("interpreter step limit exceeded".into());
            }
            match self.eval_stmt(st, env, const_env) {
                Control::Normal(v) => last = v,
                other => return other,
            }
        }
        if let Some(tail) = &block.tail {
            self.eval_expr(tail, env, const_env)
        } else {
            Control::Normal(last)
        }
    }

    fn eval_stmt(
        &mut self,
        st: &Stmt,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Control {
        match st {
            Stmt::Let {
                is_ghost,
                pattern,
                init,
                ..
            } => {
                if *is_ghost {
                    return Control::Normal(Value::Void);
                }
                let val = match self.eval_expr(init, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                bind_pat(pattern, val, env);
                Control::Normal(Value::Void)
            }
            Stmt::Var {
                is_ghost,
                name,
                init,
                ..
            } => {
                if *is_ghost {
                    return Control::Normal(Value::Void);
                }
                let val = match self.eval_expr(init, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                env.insert(name.name.clone(), val);
                Control::Normal(Value::Void)
            }
            Stmt::Assign {
                target, op, value, ..
            } => {
                let rhs = match self.eval_expr(value, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let new_val = if *op == AssignOp::Assign {
                    rhs
                } else {
                    let cur = match self.eval_expr(target, env, const_env) {
                        Control::Normal(v) => v,
                        other => return other,
                    };
                    match (op, cur, rhs) {
                        (AssignOp::AddAssign, Value::Int(a), Value::Int(b)) => Value::Int(a + b),
                        (AssignOp::SubAssign, Value::Int(a), Value::Int(b)) => Value::Int(a - b),
                        (AssignOp::MulAssign, Value::Int(a), Value::Int(b)) => Value::Int(a * b),
                        _ => return Control::Trap("invalid compound assign".into()),
                    }
                };
                if let Err(e) = self.write_place(target, new_val, env, const_env) {
                    return Control::Trap(e);
                }
                Control::Normal(Value::Void)
            }
            Stmt::Expr { expr, .. } => match self.eval_expr(expr, env, const_env) {
                Control::Normal(_) => Control::Normal(Value::Void),
                other => other,
            },
            Stmt::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let c = match self.eval_expr(cond, env, const_env) {
                    Control::Normal(Value::Bool(b)) => b,
                    Control::Normal(_) => return Control::Trap("if cond not bool".into()),
                    other => return other,
                };
                if c {
                    self.eval_block(then_block, env, const_env)
                } else if let Some(eb) = else_branch {
                    match eb {
                        StmtElse::Block(b) => self.eval_block(b, env, const_env),
                        StmtElse::If(s) => self.eval_stmt(s, env, const_env),
                    }
                } else {
                    Control::Normal(Value::Void)
                }
            }
            Stmt::While { cond, body, .. } => {
                loop {
                    let c = match self.eval_expr(cond, env, const_env) {
                        Control::Normal(Value::Bool(b)) => b,
                        Control::Normal(_) => return Control::Trap("while cond not bool".into()),
                        other => return other,
                    };
                    if !c {
                        break;
                    }
                    match self.eval_block(body, env, const_env) {
                        Control::Normal(_) | Control::Continue => {}
                        Control::Break => break,
                        other => return other,
                    }
                }
                Control::Normal(Value::Void)
            }
            Stmt::For {
                var,
                iter_lo,
                iter_hi: Some((hi, inclusive)),
                body,
                ..
            } => {
                let lo_v = match self.eval_expr(iter_lo, env, const_env) {
                    Control::Normal(Value::Int(n)) => n,
                    Control::Normal(_) => return Control::Trap("for lo not int".into()),
                    other => return other,
                };
                let hi_v = match self.eval_expr(hi, env, const_env) {
                    Control::Normal(Value::Int(n)) => n,
                    Control::Normal(_) => return Control::Trap("for hi not int".into()),
                    other => return other,
                };
                let end = if *inclusive { hi_v + 1 } else { hi_v };
                for i in lo_v..end {
                    env.insert(var.name.clone(), Value::Int(i));
                    match self.eval_block(body, env, const_env) {
                        Control::Normal(_) | Control::Continue => {}
                        Control::Break => break,
                        other => return other,
                    }
                }
                env.remove(&var.name);
                Control::Normal(Value::Void)
            }
            Stmt::Return(val, _) => {
                let v = if let Some(e) = val {
                    match self.eval_expr(e, env, const_env) {
                        Control::Normal(v) => v,
                        other => return other,
                    }
                } else {
                    Value::Void
                };
                Control::Return(v)
            }
            Stmt::Fail(e, _) => {
                let v = match self.eval_expr(e, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                Control::Fail(v)
            }
            Stmt::Assert(e, _) => match self.eval_expr(e, env, const_env) {
                Control::Normal(Value::Bool(true)) => Control::Normal(Value::Void),
                Control::Normal(Value::Bool(false)) => Control::Trap("assertion failed".into()),
                Control::Normal(_) => Control::Trap("assert condition not bool".into()),
                other => other,
            },
            Stmt::Break(_) => Control::Break,
            Stmt::Continue(_) => Control::Continue,
            Stmt::Block(b) => self.eval_block(b, env, const_env),
            _ => Control::Normal(Value::Void),
        }
    }

    fn eval_expr(
        &mut self,
        expr: &Expr,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Control {
        match &expr.kind {
            ExprKind::Lit(lit) => Control::Normal(match lit {
                Literal::Int(v, _) => Value::Int(*v as i128),
                Literal::Float(f, _) => Value::Float(*f),
                Literal::Bool(b) => Value::Bool(*b),
                Literal::Char(c, _) => Value::Int(*c as i128),
                Literal::Str(s, _) => Value::Str(s.clone()),
                Literal::ByteStr(bs, _) => {
                    Value::Array(bs.iter().map(|&b| Value::Int(b as i128)).collect())
                }
            }),
            ExprKind::Ident(id) => {
                if let Some(v) = env.get(&id.name) {
                    Control::Normal(v.clone())
                } else if let Some(&c) = const_env.get(&id.name) {
                    Control::Normal(Value::Int(c))
                } else if let Some(c) = self.pkg.consts.get(&id.name) {
                    match c.val {
                        ConstVal::Int(n) => Control::Normal(Value::Int(n)),
                        ConstVal::Bool(b) => Control::Normal(Value::Bool(b)),
                        _ => Control::Trap(format!("unresolved const '{}'", id.name)),
                    }
                } else {
                    Control::Trap(format!("unresolved runtime ident '{}'", id.name))
                }
            }
            ExprKind::DotIdent(id) => Control::Normal(Value::Enum {
                variant: id.name.clone(),
                payload: None,
            }),
            ExprKind::Paren(e) => self.eval_expr(e, env, const_env),
            ExprKind::ArrayList(es) => {
                let mut out = Vec::with_capacity(es.len());
                for e in es {
                    match self.eval_expr(e, env, const_env) {
                        Control::Normal(v) => out.push(v),
                        other => return other,
                    }
                }
                Control::Normal(Value::Array(out))
            }
            ExprKind::ArrayRepeat { elem, len } => {
                let ev = match self.eval_expr(elem, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let lv = match self.eval_expr(len, env, const_env) {
                    Control::Normal(Value::Int(n)) if n >= 0 => n as usize,
                    Control::Normal(_) => return Control::Trap("invalid repeat len".into()),
                    other => return other,
                };
                Control::Normal(Value::Array(vec![ev; lv]))
            }
            ExprKind::StructLit { head, fields } => {
                let sname = match &head.kind {
                    ExprKind::Ident(id) => id.name.clone(),
                    _ => "Struct".into(),
                };
                let mut map = BTreeMap::new();
                for f in fields {
                    let v = if let Some(ve) = &f.value {
                        match self.eval_expr(ve, env, const_env) {
                            Control::Normal(v) => v,
                            other => return other,
                        }
                    } else if let Some(v) = env.get(&f.name.name) {
                        v.clone()
                    } else {
                        return Control::Trap(format!("missing field '{}'", f.name.name));
                    };
                    map.insert(f.name.name.clone(), v);
                }
                Control::Normal(Value::Struct {
                    name: sname,
                    fields: map,
                })
            }
            ExprKind::Field { base, field } => {
                let b = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                match b {
                    Value::Array(arr) if field.name == "len" => {
                        Control::Normal(Value::Int(arr.len() as i128))
                    }
                    Value::Str(s) if field.name == "len" => {
                        Control::Normal(Value::Int(s.len() as i128))
                    }
                    Value::Struct { fields, .. } => fields
                        .get(&field.name)
                        .cloned()
                        .map(Control::Normal)
                        .unwrap_or_else(|| Control::Trap(format!("missing field '{}'", field.name))),
                    _ => Control::Trap(format!("cannot read field '{}'", field.name)),
                }
            }
            ExprKind::Bracket { base, args } => {
                let b = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let Value::Array(arr) = b else {
                    return Control::Trap("index base is not an array/slice".into());
                };
                match &args[0] {
                    IndexArg::Expr(ix) => {
                        let i = match self.eval_expr(ix, env, const_env) {
                            Control::Normal(Value::Int(n)) => n,
                            Control::Normal(_) => return Control::Trap("index not int".into()),
                            other => return other,
                        };
                        if i < 0 || (i as usize) >= arr.len() {
                            Control::Trap(format!("index out of bounds: {i} >= {}", arr.len()))
                        } else {
                            Control::Normal(arr[i as usize].clone())
                        }
                    }
                    IndexArg::Range { lo, hi, inclusive, .. } => {
                        let l = if let Some(le) = lo {
                            match self.eval_expr(le, env, const_env) {
                                Control::Normal(Value::Int(n)) => n as usize,
                                _ => return Control::Trap("slice lo error".into()),
                            }
                        } else {
                            0
                        };
                        let h = if let Some(he) = hi {
                            match self.eval_expr(he, env, const_env) {
                                Control::Normal(Value::Int(n)) => {
                                    if *inclusive {
                                        (n + 1) as usize
                                    } else {
                                        n as usize
                                    }
                                }
                                _ => return Control::Trap("slice hi error".into()),
                            }
                        } else {
                            arr.len()
                        };
                        if l > h || h > arr.len() {
                            Control::Trap(format!("slice bounds {l}..{h} out of 0..{}", arr.len()))
                        } else {
                            Control::Normal(Value::Array(arr[l..h].to_vec()))
                        }
                    }
                }
            }
            ExprKind::Unary { op, expr: inner } => {
                let v = match self.eval_expr(inner, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                match (op, v) {
                    (UnaryOp::Neg, Value::Int(n)) => Control::Normal(Value::Int(-n)),
                    (UnaryOp::Not, Value::Bool(b)) => Control::Normal(Value::Bool(!b)),
                    (UnaryOp::Copy, v) => Control::Normal(v),
                    (UnaryOp::Try, Value::Ok(v)) => Control::Normal(*v),
                    (UnaryOp::Try, Value::Err(e)) => Control::Fail(*e),
                    _ => Control::Trap("invalid unary op".into()),
                }
            }
            ExprKind::Binary { op, left, right } => {
                if *op == BinOp::And {
                    return match self.eval_expr(left, env, const_env) {
                        Control::Normal(Value::Bool(false)) => Control::Normal(Value::Bool(false)),
                        Control::Normal(Value::Bool(true)) => self.eval_expr(right, env, const_env),
                        other => other,
                    };
                }
                if *op == BinOp::Or {
                    return match self.eval_expr(left, env, const_env) {
                        Control::Normal(Value::Bool(true)) => Control::Normal(Value::Bool(true)),
                        Control::Normal(Value::Bool(false)) => self.eval_expr(right, env, const_env),
                        other => other,
                    };
                }
                let l = match self.eval_expr(left, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let r = match self.eval_expr(right, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                match (op, l, r) {
                    (BinOp::Add, Value::Int(a), Value::Int(b)) => Control::Normal(Value::Int(a + b)),
                    (BinOp::Sub, Value::Int(a), Value::Int(b)) => Control::Normal(Value::Int(a - b)),
                    (BinOp::Mul, Value::Int(a), Value::Int(b)) => Control::Normal(Value::Int(a * b)),
                    (BinOp::Div, Value::Int(a), Value::Int(b)) if b != 0 => {
                        Control::Normal(Value::Int(a / b))
                    }
                    (BinOp::Rem, Value::Int(a), Value::Int(b)) if b != 0 => {
                        Control::Normal(Value::Int(a % b))
                    }
                    (BinOp::Shl, Value::Int(a), Value::Int(b)) => {
                        Control::Normal(Value::Int(a << (b as u32)))
                    }
                    (BinOp::Shr, Value::Int(a), Value::Int(b)) => {
                        Control::Normal(Value::Int(a >> (b as u32)))
                    }
                    (BinOp::BitAnd, Value::Int(a), Value::Int(b)) => {
                        Control::Normal(Value::Int(a & b))
                    }
                    (BinOp::BitOr, Value::Int(a), Value::Int(b)) => {
                        Control::Normal(Value::Int(a | b))
                    }
                    (BinOp::BitXor, Value::Int(a), Value::Int(b)) => {
                        Control::Normal(Value::Int(a ^ b))
                    }
                    (BinOp::Eq, a, b) => Control::Normal(Value::Bool(a == b)),
                    (BinOp::Ne, a, b) => Control::Normal(Value::Bool(a != b)),
                    (BinOp::Lt, Value::Int(a), Value::Int(b)) => Control::Normal(Value::Bool(a < b)),
                    (BinOp::Le, Value::Int(a), Value::Int(b)) => Control::Normal(Value::Bool(a <= b)),
                    (BinOp::Gt, Value::Int(a), Value::Int(b)) => Control::Normal(Value::Bool(a > b)),
                    (BinOp::Ge, Value::Int(a), Value::Int(b)) => Control::Normal(Value::Bool(a >= b)),
                    _ => Control::Trap("invalid binary op".into()),
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = match self.eval_expr(cond, env, const_env) {
                    Control::Normal(Value::Bool(b)) => b,
                    Control::Normal(_) => return Control::Trap("if cond not bool".into()),
                    other => return other,
                };
                if c {
                    self.eval_block(then_block, env, const_env)
                } else {
                    match else_branch.as_ref() {
                        ElseBranch::Block(b) => self.eval_block(b, env, const_env),
                        ElseBranch::If(e) => self.eval_expr(e, env, const_env),
                    }
                }
            }
            ExprKind::AtCall { func, args } => {
                let mut vals = Vec::new();
                for a in args {
                    match self.eval_expr(&a.expr, env, const_env) {
                        Control::Normal(v) => vals.push(v),
                        other => return other,
                    }
                }
                match (func, vals.as_slice()) {
                    (AtFn::WrapAdd, [Value::Int(a), Value::Int(b)]) => {
                        Control::Normal(Value::Int((*a as u8).wrapping_add(*b as u8) as i128))
                    }
                    (AtFn::WrapSub, [Value::Int(a), Value::Int(b)]) => {
                        Control::Normal(Value::Int((*a as u8).wrapping_sub(*b as u8) as i128))
                    }
                    (AtFn::WrapMul, [Value::Int(a), Value::Int(b)]) => {
                        Control::Normal(Value::Int((*a as u8).wrapping_mul(*b as u8) as i128))
                    }
                    _ => Control::Trap("unsupported @-intrinsic in interpreter".into()),
                }
            }
            ExprKind::Call { callee, args } => self.eval_call(callee, args, env, const_env),
            _ => Control::Trap("unsupported expression in interpreter".into()),
        }
    }

    fn eval_call(
        &mut self,
        callee: &Expr,
        args: &[Arg],
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Control {
        // Method / associated call.
        if let ExprKind::Field { base, field } = &callee.kind {
            if field.name == "expect" {
                let recv = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                return match recv {
                    Value::Ok(v) => Control::Normal(*v),
                    Value::Option(Some(v)) => Control::Normal(*v),
                    _ => Control::Trap("expect failed".into()),
                };
            }
            if let ExprKind::Ident(id) = &base.kind {
                if field.name == "exact"
                    && matches!(
                        id.name.as_str(),
                        "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64"
                    )
                {
                    return self.eval_expr(&args[0].expr, env, const_env);
                }
            }
            // Associated call on generic struct: `RingBuf[u32, 4].new(0)`.
            if let ExprKind::Bracket {
                base: ty_base,
                args: targs,
            } = &base.kind
            {
                if let ExprKind::Ident(ty_id) = &ty_base.kind {
                    if let Some(m) = self.pkg.lookup_method(&ty_id.name, &field.name).cloned() {
                        let mut sub_consts = const_env.clone();
                        for (tp, ta) in m.owner_tparams.iter().zip(targs.iter()) {
                            if tp.is_const {
                                if let IndexArg::Expr(e) = ta {
                                    if let Control::Normal(Value::Int(n)) =
                                        self.eval_expr(e, env, const_env)
                                    {
                                        sub_consts.insert(tp.name.clone(), n);
                                    }
                                }
                            }
                        }
                        let mut eval_args = Vec::new();
                        for a in args {
                            match self.eval_expr(&a.expr, env, const_env) {
                                Control::Normal(v) => eval_args.push(v),
                                other => return other,
                            }
                        }
                        return match self.call_fn(&m, &sub_consts, eval_args) {
                            Ok(mut v) => {
                                // Stamp concrete struct name + const bindings in Value::Struct.
                                if let Value::Struct {
                                    ref mut name,
                                    ref mut fields,
                                } = v
                                {
                                    *name = ty_id.name.clone();
                                    for (k, c) in &sub_consts {
                                        fields.insert(format!("__const_{k}"), Value::Int(*c));
                                    }
                                }
                                Control::Normal(v)
                            }
                            Err(e) => Control::Trap(e),
                        };
                    }
                }
            }

            // Instance method call: `r.push(take 10)` or `self.slot(i)`.
            let recv_val = match self.eval_expr(base, env, const_env) {
                Control::Normal(v) => v,
                other => return other,
            };
            if let Value::Struct {
                ref name,
                ref fields,
            } = recv_val
            {
                if let Some(m) = self.pkg.lookup_method(name, &field.name).cloned() {
                    let mut sub_consts = const_env.clone();
                    for (k, v) in fields {
                        if let (Some(cn), Value::Int(n)) = (k.strip_prefix("__const_"), v) {
                            sub_consts.insert(cn.to_string(), *n);
                        }
                    }
                    let mut call_env = BTreeMap::new();
                    for (k, c) in &sub_consts {
                        call_env.insert(k.clone(), Value::Int(*c));
                    }
                    call_env.insert("self".into(), recv_val.clone());
                    for (p, a) in m.params.iter().skip(1).zip(args.iter()) {
                        match self.eval_expr(&a.expr, env, const_env) {
                            Control::Normal(v) => {
                                call_env.insert(p.name.clone(), v);
                            }
                            other => return other,
                        }
                    }
                    let is_err_union = matches!(m.ret.ty, Ty::ErrorUnion { .. });
                    let res = self.eval_block(m.body.as_ref().unwrap(), &mut call_env, &sub_consts);
                    // Propagate `inout self` mutation back to caller's place!
                    if m.params.first().is_some_and(|p| p.mode == Mode::Inout) {
                        if let Some(new_self) = call_env.get("self").cloned() {
                            let _ = self.write_place(base, new_self, env, const_env);
                        }
                    }
                    return match res {
                        Control::Normal(v) | Control::Return(v) => {
                            if is_err_union {
                                Control::Normal(Value::Ok(Box::new(v)))
                            } else {
                                Control::Normal(v)
                            }
                        }
                        Control::Fail(e) => Control::Normal(Value::Err(Box::new(e))),
                        other => other,
                    };
                }
            }
        }

        // Direct call.
        if let ExprKind::Ident(id) = &callee.kind {
            if matches!(
                id.name.as_str(),
                "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64"
            ) && args.len() == 1
            {
                return self.eval_expr(&args[0].expr, env, const_env);
            }
            if let Some(f) = self.pkg.lookup_fn(&id.name).cloned() {
                let mut call_env = BTreeMap::new();
                for (p, a) in f.params.iter().zip(args.iter()) {
                    match self.eval_expr(&a.expr, env, const_env) {
                        Control::Normal(v) => {
                            call_env.insert(p.name.clone(), v);
                        }
                        other => return other,
                    }
                }
                let is_err_union = matches!(f.ret.ty, Ty::ErrorUnion { .. });
                let res = self.eval_block(f.body.as_ref().unwrap(), &mut call_env, const_env);
                for (p, a) in f.params.iter().zip(args.iter()) {
                    if p.mode == Mode::Inout {
                        if let Some(v) = call_env.get(&p.name).cloned() {
                            let _ = self.write_place(&a.expr, v, env, const_env);
                        }
                    }
                }
                return match res {
                    Control::Normal(v) | Control::Return(v) => {
                        if is_err_union {
                            Control::Normal(Value::Ok(Box::new(v)))
                        } else {
                            Control::Normal(v)
                        }
                    }
                    Control::Fail(e) => Control::Normal(Value::Err(Box::new(e))),
                    other => other,
                };
            }
        }

        Control::Trap("unresolved call in interpreter".into())
    }

    fn write_place(
        &mut self,
        place: &Expr,
        val: Value,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Result<(), String> {
        match &place.kind {
            ExprKind::Ident(id) => {
                env.insert(id.name.clone(), val);
                Ok(())
            }
            ExprKind::Field { base, field } => {
                let mut b = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    _ => return Err("failed to read base place".into()),
                };
                if let Value::Struct { ref mut fields, .. } = b {
                    fields.insert(field.name.clone(), val);
                    self.write_place(base, b, env, const_env)
                } else {
                    Err("field write on non-struct".into())
                }
            }
            ExprKind::Bracket { base, args } => {
                let mut b = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    _ => return Err("failed to read array place".into()),
                };
                let IndexArg::Expr(ix) = &args[0] else {
                    return Err("cannot assign to slice".into());
                };
                let i = match self.eval_expr(ix, env, const_env) {
                    Control::Normal(Value::Int(n)) => n as usize,
                    _ => return Err("index not int".into()),
                };
                if let Value::Array(ref mut arr) = b {
                    if i >= arr.len() {
                        return Err(format!("index {i} out of bounds {}", arr.len()));
                    }
                    arr[i] = val;
                    self.write_place(base, b, env, const_env)
                } else {
                    Err("index write on non-array".into())
                }
            }
            _ => Err("unsupported assignment place".into()),
        }
    }
}

fn bind_pat(pat: &Pattern, val: Value, env: &mut BTreeMap<String, Value>) {
    if let Some(atom) = pat.atoms.first() {
        match atom {
            PatAtom::Path { path, .. } => {
                if let Some(id) = path.as_single() {
                    env.insert(id.name.clone(), val);
                }
            }
            PatAtom::Struct { fields, .. } => {
                if let Value::Struct { fields: map, .. } = val {
                    for fp in fields {
                        if let Some(v) = map.get(&fp.name.name).cloned() {
                            if let Some(p) = &fp.pat {
                                bind_pat(p, v, env);
                            } else {
                                env.insert(fp.name.name.clone(), v);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
