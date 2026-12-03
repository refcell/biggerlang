use crate::bigint::BigInt;
use crate::simplex::{solve_lia, LiaResult, LinConstraint};
use std::collections::{BTreeMap, BTreeSet};

/// Symbolic integer/array term in BiggerLang's decidable SMT fragment (§6.3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Term {
    Const(i128),
    Var(String),
    Lin {
        terms: BTreeMap<Term, i128>,
        constant: i128,
    },
    Ite(Box<Formula>, Box<Term>, Box<Term>),
    Select(Box<Term>, Box<Term>),
    Store(Box<Term>, Box<Term>, Box<Term>),
    Repeat(Box<Term>, Box<Term>),
    Sum {
        arr: Box<Term>,
        lo: Box<Term>,
        hi: Box<Term>,
    },
    Uninterp(String, Vec<Term>),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Formula {
    Bool(bool),
    Le(Term, Term),
    Eq(Term, Term),
    Not(Box<Formula>),
    And(Vec<Formula>),
    Or(Vec<Formula>),
    Forall {
        var: String,
        lo: Term,
        hi: Term,
        body: Box<Formula>,
    },
}

#[derive(Debug, Clone)]
pub enum ProofResult {
    Proved,
    Counterexample(BTreeMap<String, i128>),
    Unknown(String),
}

impl Term {
    pub fn var(name: impl Into<String>) -> Self {
        Term::Var(name.into())
    }

    pub fn c(v: i128) -> Self {
        Term::Const(v)
    }

    pub fn add(a: Term, b: Term) -> Term {
        let mut map = BTreeMap::new();
        let mut constant = 0i128;
        accumulate_term(&a, 1, &mut map, &mut constant);
        accumulate_term(&b, 1, &mut map, &mut constant);
        canonical_lin(map, constant)
    }

    pub fn sub(a: Term, b: Term) -> Term {
        let mut map = BTreeMap::new();
        let mut constant = 0i128;
        accumulate_term(&a, 1, &mut map, &mut constant);
        accumulate_term(&b, -1, &mut map, &mut constant);
        canonical_lin(map, constant)
    }

    pub fn mul_const(a: Term, k: i128) -> Term {
        if k == 0 {
            return Term::Const(0);
        }
        let mut map = BTreeMap::new();
        let mut constant = 0i128;
        accumulate_term(&a, k, &mut map, &mut constant);
        canonical_lin(map, constant)
    }

    pub fn neg(a: Term) -> Term {
        Term::mul_const(a, -1)
    }

    pub fn select(arr: Term, idx: Term) -> Term {
        match arr {
            Term::Repeat(val, _) => *val,
            Term::Store(_inner, s_idx, s_val) if s_idx.as_ref() == &idx => *s_val,
            other => Term::Select(Box::new(other), Box::new(idx)),
        }
    }

    pub fn store(arr: Term, idx: Term, val: Term) -> Term {
        Term::Store(Box::new(arr), Box::new(idx), Box::new(val))
    }

    pub fn repeat(val: Term, len: Term) -> Term {
        Term::Repeat(Box::new(val), Box::new(len))
    }

    pub fn sum(arr: Term, lo: Term, hi: Term) -> Term {
        normalize_sum(arr, lo, hi)
    }

    pub fn subst_var(&self, name: &str, replacement: &Term) -> Term {
        match self {
            Term::Const(c) => Term::Const(*c),
            Term::Var(v) => {
                if v == name {
                    replacement.clone()
                } else {
                    self.clone()
                }
            }
            Term::Lin { terms, constant } => {
                let mut map = BTreeMap::new();
                let mut c = *constant;
                for (t, &coef) in terms {
                    let st = t.subst_var(name, replacement);
                    accumulate_term(&st, coef, &mut map, &mut c);
                }
                canonical_lin(map, c)
            }
            Term::Ite(cond, t, e) => Term::Ite(
                Box::new(cond.subst_var(name, replacement)),
                Box::new(t.subst_var(name, replacement)),
                Box::new(e.subst_var(name, replacement)),
            ),
            Term::Select(a, i) => Term::select(
                a.subst_var(name, replacement),
                i.subst_var(name, replacement),
            ),
            Term::Store(a, i, v) => Term::store(
                a.subst_var(name, replacement),
                i.subst_var(name, replacement),
                v.subst_var(name, replacement),
            ),
            Term::Repeat(v, l) => Term::repeat(
                v.subst_var(name, replacement),
                l.subst_var(name, replacement),
            ),
            Term::Sum { arr, lo, hi } => Term::sum(
                arr.subst_var(name, replacement),
                lo.subst_var(name, replacement),
                hi.subst_var(name, replacement),
            ),
            Term::Uninterp(f, args) => Term::Uninterp(
                f.clone(),
                args.iter().map(|a| a.subst_var(name, replacement)).collect(),
            ),
        }
    }

    pub fn replace_subterm(&self, target: &Term, replacement: &Term) -> Term {
        if self == target {
            return replacement.clone();
        }
        match self {
            Term::Const(_) | Term::Var(_) => self.clone(),
            Term::Lin { terms, constant } => {
                let mut map = BTreeMap::new();
                let mut c = *constant;
                for (t, &coef) in terms {
                    let nt = t.replace_subterm(target, replacement);
                    accumulate_term(&nt, coef, &mut map, &mut c);
                }
                canonical_lin(map, c)
            }
            Term::Ite(cond, t, e) => Term::Ite(
                Box::new(cond.replace_subterm(target, replacement)),
                Box::new(t.replace_subterm(target, replacement)),
                Box::new(e.replace_subterm(target, replacement)),
            ),
            Term::Select(a, i) => Term::select(
                a.replace_subterm(target, replacement),
                i.replace_subterm(target, replacement),
            ),
            Term::Store(a, i, v) => Term::store(
                a.replace_subterm(target, replacement),
                i.replace_subterm(target, replacement),
                v.replace_subterm(target, replacement),
            ),
            Term::Repeat(v, l) => Term::repeat(
                v.replace_subterm(target, replacement),
                l.replace_subterm(target, replacement),
            ),
            Term::Sum { arr, lo, hi } => Term::sum(
                arr.replace_subterm(target, replacement),
                lo.replace_subterm(target, replacement),
                hi.replace_subterm(target, replacement),
            ),
            Term::Uninterp(f, args) => Term::Uninterp(
                f.clone(),
                args.iter()
                    .map(|a| a.replace_subterm(target, replacement))
                    .collect(),
            ),
        }
    }
}

/// Certified `@sum` reducer algebraic simplification (§6.3):
/// - Repeat axiom: `@sum(lo..hi, repeat(0, _)) == 0`, `@sum(lo..hi, repeat(c, _)) == c * (hi - lo)`.
/// - Point-update axiom: `@sum(lo..hi, store(a, idx, v)) == @sum(lo..hi, a) - select(a, idx) + v`
///   (applicable whenever `idx` is in `[lo, hi)`, which is verified at the store's bounds VC).
fn normalize_sum(arr: Term, lo: Term, hi: Term) -> Term {
    match arr {
        Term::Repeat(v, _) => match *v {
            Term::Const(0) => Term::Const(0),
            Term::Const(c) => Term::mul_const(Term::sub(hi, lo), c),
            other => Term::Sum {
                arr: Box::new(Term::Repeat(Box::new(other), Box::new(hi.clone()))),
                lo: Box::new(lo),
                hi: Box::new(hi),
            },
        },
        Term::Store(inner, idx, new_v) => {
            let base_sum = normalize_sum(*inner.clone(), lo, hi);
            let old_elem = Term::select(*inner, *idx);
            Term::add(Term::sub(base_sum, old_elem), *new_v)
        }
        other => Term::Sum {
            arr: Box::new(other),
            lo: Box::new(lo),
            hi: Box::new(hi),
        },
    }
}

fn accumulate_term(t: &Term, scale: i128, map: &mut BTreeMap<Term, i128>, constant: &mut i128) {
    if scale == 0 {
        return;
    }
    match t {
        Term::Const(c) => {
            *constant = constant.saturating_add(c.saturating_mul(scale));
        }
        Term::Lin {
            terms,
            constant: c,
        } => {
            *constant = constant.saturating_add(c.saturating_mul(scale));
            for (sub, &coef) in terms {
                let entry = map.entry(sub.clone()).or_insert(0);
                *entry = entry.saturating_add(coef.saturating_mul(scale));
                if *entry == 0 {
                    map.remove(sub);
                }
            }
        }
        other => {
            let entry = map.entry(other.clone()).or_insert(0);
            *entry = entry.saturating_add(scale);
            if *entry == 0 {
                map.remove(other);
            }
        }
    }
}

fn canonical_lin(map: BTreeMap<Term, i128>, constant: i128) -> Term {
    if map.is_empty() {
        return Term::Const(constant);
    }
    if map.len() == 1 && constant == 0 {
        let (t, c) = map.iter().next().unwrap();
        if *c == 1 {
            return t.clone();
        }
    }
    Term::Lin {
        terms: map,
        constant,
    }
}

impl Formula {
    pub fn le(a: Term, b: Term) -> Self {
        let diff = Term::sub(a, b);
        if let Term::Const(c) = diff {
            return Formula::Bool(c <= 0);
        }
        Formula::Le(diff, Term::Const(0))
    }

    pub fn lt(a: Term, b: Term) -> Self {
        Formula::le(Term::add(a, Term::Const(1)), b)
    }

    pub fn ge(a: Term, b: Term) -> Self {
        Formula::le(b, a)
    }

    pub fn gt(a: Term, b: Term) -> Self {
        Formula::lt(b, a)
    }

    pub fn eq(a: Term, b: Term) -> Self {
        let diff = Term::sub(a, b);
        if let Term::Const(c) = diff {
            return Formula::Bool(c == 0);
        }
        Formula::Eq(diff, Term::Const(0))
    }

    pub fn ne(a: Term, b: Term) -> Self {
        Formula::not(Formula::eq(a, b))
    }

    pub fn not(f: Formula) -> Self {
        match f {
            Formula::Bool(b) => Formula::Bool(!b),
            Formula::Not(inner) => *inner,
            Formula::Le(a, b) => Formula::lt(b, a),
            other => Formula::Not(Box::new(other)),
        }
    }

    pub fn and(items: Vec<Formula>) -> Self {
        let mut flat = Vec::new();
        for f in items {
            match f {
                Formula::Bool(true) => {}
                Formula::Bool(false) => return Formula::Bool(false),
                Formula::And(sub) => flat.extend(sub),
                other => flat.push(other),
            }
        }
        match flat.len() {
            0 => Formula::Bool(true),
            1 => flat.into_iter().next().unwrap(),
            _ => Formula::And(flat),
        }
    }

    pub fn or(items: Vec<Formula>) -> Self {
        let mut flat = Vec::new();
        for f in items {
            match f {
                Formula::Bool(false) => {}
                Formula::Bool(true) => return Formula::Bool(true),
                Formula::Or(sub) => flat.extend(sub),
                other => flat.push(other),
            }
        }
        match flat.len() {
            0 => Formula::Bool(false),
            1 => flat.into_iter().next().unwrap(),
            _ => Formula::Or(flat),
        }
    }

    pub fn implies(a: Formula, b: Formula) -> Self {
        Formula::or(vec![Formula::not(a), b])
    }

    pub fn subst_var(&self, name: &str, replacement: &Term) -> Formula {
        match self {
            Formula::Bool(b) => Formula::Bool(*b),
            Formula::Le(a, b) => Formula::le(
                a.subst_var(name, replacement),
                b.subst_var(name, replacement),
            ),
            Formula::Eq(a, b) => Formula::eq(
                a.subst_var(name, replacement),
                b.subst_var(name, replacement),
            ),
            Formula::Not(inner) => Formula::not(inner.subst_var(name, replacement)),
            Formula::And(v) => {
                Formula::and(v.iter().map(|f| f.subst_var(name, replacement)).collect())
            }
            Formula::Or(v) => {
                Formula::or(v.iter().map(|f| f.subst_var(name, replacement)).collect())
            }
            Formula::Forall { var, lo, hi, body } => {
                if var == name {
                    self.clone()
                } else {
                    Formula::Forall {
                        var: var.clone(),
                        lo: lo.subst_var(name, replacement),
                        hi: hi.subst_var(name, replacement),
                        body: Box::new(body.subst_var(name, replacement)),
                    }
                }
            }
        }
    }

    pub fn replace_subterm(&self, target: &Term, replacement: &Term) -> Formula {
        match self {
            Formula::Bool(b) => Formula::Bool(*b),
            Formula::Le(a, b) => Formula::le(
                a.replace_subterm(target, replacement),
                b.replace_subterm(target, replacement),
            ),
            Formula::Eq(a, b) => Formula::eq(
                a.replace_subterm(target, replacement),
                b.replace_subterm(target, replacement),
            ),
            Formula::Not(inner) => Formula::not(inner.replace_subterm(target, replacement)),
            Formula::And(v) => Formula::and(
                v.iter()
                    .map(|f| f.replace_subterm(target, replacement))
                    .collect(),
            ),
            Formula::Or(v) => Formula::or(
                v.iter()
                    .map(|f| f.replace_subterm(target, replacement))
                    .collect(),
            ),
            Formula::Forall { var, lo, hi, body } => Formula::Forall {
                var: var.clone(),
                lo: lo.replace_subterm(target, replacement),
                hi: hi.replace_subterm(target, replacement),
                body: Box::new(body.replace_subterm(target, replacement)),
            },
        }
    }
}

/// Prove `assumptions |= goal` by checking `UNSAT(assumptions ∧ ¬goal)` in DPLL(T)+Simplex+Arrays.
pub fn prove(assumptions: &[Formula], goal: &Formula) -> ProofResult {
    // Handle top-level conjunction goals by proving each conjunct independently (faster & sharper).
    if let Formula::And(conjuncts) = goal {
        for c in conjuncts {
            match prove(assumptions, c) {
                ProofResult::Proved => {}
                other => return other,
            }
        }
        return ProofResult::Proved;
    }

    // Handle top-level `Forall` goals by Skolemization!
    if let Formula::Forall { var, lo, hi, body } = goal {
        let sk_name = format!("__sk_{var}");
        let sk = Term::var(sk_name);
        let mut ext = assumptions.to_vec();
        ext.push(Formula::le(lo.clone(), sk.clone()));
        ext.push(Formula::lt(sk.clone(), hi.clone()));
        let inst_goal = body.subst_var(var, &sk);
        return prove(&ext, &inst_goal);
    }

    // Handle top-level implications `P => Q` by moving `P` into assumptions.
    if let Formula::Or(items) = goal {
        if items.len() == 2 {
            if let Formula::Not(ant) = &items[0] {
                let mut ext = assumptions.to_vec();
                ext.push(ant.as_ref().clone());
                return prove(&ext, &items[1]);
            }
        }
    }

    // Collect universal hypotheses and ground candidate index terms for quantifier instantiation.
    let mut base_formulas = Vec::new();
    let mut foralls = Vec::new();
    for a in assumptions {
        collect_top_assumptions(a, &mut base_formulas, &mut foralls);
    }
    base_formulas.push(to_nnf(&Formula::not(goal.clone())));

    // Instantiate every `Forall` hypothesis at all relevant index terms appearing in the problem!
    if !foralls.is_empty() {
        let mut seeds: BTreeSet<Term> = BTreeSet::new();
        seeds.insert(Term::Const(0));
        for f in &base_formulas {
            collect_index_seeds(f, &mut seeds);
        }
        // Also collect index seeds from inside the forall bodies themselves (e.g. `k + 1`).
        let initial_seeds: Vec<Term> = seeds.iter().cloned().collect();
        for s in &initial_seeds {
            if let Term::Var(v) = s {
                if v.starts_with("__sk_") {
                    seeds.insert(Term::add(s.clone(), Term::Const(1)));
                }
            }
        }
        for (var, lo, hi, body) in &foralls {
            for seed in &seeds {
                let inst = Formula::implies(
                    Formula::and(vec![
                        Formula::le(lo.clone(), seed.clone()),
                        Formula::lt(seed.clone(), hi.clone()),
                    ]),
                    body.subst_var(var, seed),
                );
                base_formulas.push(to_nnf(&inst));
            }
        }
    }

    let mut budget = 2048usize;
    match check_sat_branch(base_formulas, &mut budget) {
        SatOutcome::Unsat => ProofResult::Proved,
        SatOutcome::Sat(model) => ProofResult::Counterexample(model),
        SatOutcome::Unknown(msg) => ProofResult::Unknown(msg),
    }
}

fn collect_top_assumptions(
    f: &Formula,
    out: &mut Vec<Formula>,
    foralls: &mut Vec<(String, Term, Term, Formula)>,
) {
    match f {
        Formula::Bool(true) => {}
        Formula::And(items) => {
            for i in items {
                collect_top_assumptions(i, out, foralls);
            }
        }
        Formula::Forall { var, lo, hi, body } => {
            foralls.push((var.clone(), lo.clone(), hi.clone(), body.as_ref().clone()));
        }
        other => out.push(to_nnf(other)),
    }
}

fn collect_index_seeds(f: &Formula, seeds: &mut BTreeSet<Term>) {
    match f {
        Formula::Bool(_) => {}
        Formula::Le(a, b) | Formula::Eq(a, b) => {
            collect_term_seeds(a, seeds);
            collect_term_seeds(b, seeds);
        }
        Formula::Not(x) => collect_index_seeds(x, seeds),
        Formula::And(v) | Formula::Or(v) => {
            for x in v {
                collect_index_seeds(x, seeds);
            }
        }
        Formula::Forall { lo, hi, body, .. } => {
            collect_term_seeds(lo, seeds);
            collect_term_seeds(hi, seeds);
            collect_index_seeds(body, seeds);
        }
    }
}

fn collect_term_seeds(t: &Term, seeds: &mut BTreeSet<Term>) {
    match t {
        Term::Var(v) if v.starts_with("__sk_") => {
            seeds.insert(t.clone());
        }
        Term::Select(a, i) => {
            seeds.insert(i.as_ref().clone());
            collect_term_seeds(a, seeds);
            collect_term_seeds(i, seeds);
        }
        Term::Store(a, i, v) => {
            seeds.insert(i.as_ref().clone());
            collect_term_seeds(a, seeds);
            collect_term_seeds(i, seeds);
            collect_term_seeds(v, seeds);
        }
        Term::Lin { terms, .. } => {
            for sub in terms.keys() {
                collect_term_seeds(sub, seeds);
            }
        }
        Term::Ite(c, t1, t2) => {
            collect_index_seeds(c, seeds);
            collect_term_seeds(t1, seeds);
            collect_term_seeds(t2, seeds);
        }
        Term::Sum { arr, lo, hi } => {
            collect_term_seeds(arr, seeds);
            collect_term_seeds(lo, seeds);
            collect_term_seeds(hi, seeds);
        }
        Term::Uninterp(_, args) => {
            for a in args {
                collect_term_seeds(a, seeds);
            }
        }
        _ => {}
    }
}

/// Convert a formula into Negation Normal Form (eliminating `Not` above `And`/`Or`/`Le`,
/// turning `Not(Eq(a, b))` into `a < b || a > b`).
fn to_nnf(f: &Formula) -> Formula {
    match f {
        Formula::Bool(b) => Formula::Bool(*b),
        Formula::Le(a, b) => Formula::le(a.clone(), b.clone()),
        Formula::Eq(a, b) => Formula::eq(a.clone(), b.clone()),
        Formula::And(v) => Formula::and(v.iter().map(to_nnf).collect()),
        Formula::Or(v) => Formula::or(v.iter().map(to_nnf).collect()),
        Formula::Forall { var, lo, hi, body } => Formula::Forall {
            var: var.clone(),
            lo: lo.clone(),
            hi: hi.clone(),
            body: Box::new(to_nnf(body)),
        },
        Formula::Not(inner) => match inner.as_ref() {
            Formula::Bool(b) => Formula::Bool(!b),
            Formula::Not(x) => to_nnf(x),
            Formula::Le(a, b) => Formula::lt(b.clone(), a.clone()),
            Formula::Eq(a, b) => Formula::or(vec![
                Formula::lt(a.clone(), b.clone()),
                Formula::gt(a.clone(), b.clone()),
            ]),
            Formula::And(v) => Formula::or(v.iter().map(|x| to_nnf(&Formula::not(x.clone()))).collect()),
            Formula::Or(v) => Formula::and(v.iter().map(|x| to_nnf(&Formula::not(x.clone()))).collect()),
            other => Formula::Not(Box::new(other.clone())),
        },
    }
}

enum SatOutcome {
    Sat(BTreeMap<String, i128>),
    Unsat,
    Unknown(String),
}

fn check_sat_branch(formulas: Vec<Formula>, budget: &mut usize) -> SatOutcome {
    if *budget == 0 {
        return SatOutcome::Unknown("SMT DPLL(T) branching budget exhausted".into());
    }
    *budget -= 1;

    // 1. Flatten conjunctions & detect trivial falsehoods.
    let mut flat = Vec::new();
    for f in formulas {
        match f {
            Formula::Bool(true) => {}
            Formula::Bool(false) => return SatOutcome::Unsat,
            Formula::And(sub) => {
                for s in sub {
                    if s == Formula::Bool(false) {
                        return SatOutcome::Unsat;
                    }
                    if s != Formula::Bool(true) {
                        flat.push(s);
                    }
                }
            }
            other => flat.push(other),
        }
    }

    // 2. Lift any `Ite(cond, then_t, else_t)` term inside the current branch!
    if let Some((ite_term, cond, then_t, else_t)) = find_first_ite(&flat) {
        let mut b1: Vec<Formula> = flat
            .iter()
            .map(|f| to_nnf(&f.replace_subterm(&ite_term, &then_t)))
            .collect();
        b1.push(to_nnf(&cond));
        match check_sat_branch(b1, budget) {
            SatOutcome::Unsat => {}
            other => return other,
        }
        let mut b2: Vec<Formula> = flat
            .iter()
            .map(|f| to_nnf(&f.replace_subterm(&ite_term, &else_t)))
            .collect();
        b2.push(to_nnf(&Formula::not(cond)));
        return check_sat_branch(b2, budget);
    }

    // 3. Eliminate any McCarthy `Select(Store(a, i, v), j)` term via case split!
    if let Some((sel_term, a, i, v, j)) = find_first_select_store(&flat) {
        // Branch 1: i == j -> sel_term becomes v.
        let mut b1: Vec<Formula> = flat
            .iter()
            .map(|f| to_nnf(&f.replace_subterm(&sel_term, &v)))
            .collect();
        b1.push(Formula::eq(i.clone(), j.clone()));
        match check_sat_branch(b1, budget) {
            SatOutcome::Unsat => {}
            other => return other,
        }
        // Branch 2: i != j -> sel_term becomes Select(a, j).
        let reduced = Term::select(a, j.clone());
        let mut b2: Vec<Formula> = flat
            .iter()
            .map(|f| to_nnf(&f.replace_subterm(&sel_term, &reduced)))
            .collect();
        b2.push(to_nnf(&Formula::ne(i, j)));
        return check_sat_branch(b2, budget);
    }

    // 4. Quick LIA feasibility check on currently known pure atoms (early pruning before splitting Or!).
    let mut pure_atoms = Vec::new();
    let mut disj_idx: Option<usize> = None;
    for (idx, f) in flat.iter().enumerate() {
        match f {
            Formula::Le(_, _) | Formula::Eq(_, _) => pure_atoms.push(f.clone()),
            Formula::Or(_) if disj_idx.is_none() => disj_idx = Some(idx),
            _ => {}
        }
    }

    let lia_check = solve_pure_atoms(&pure_atoms);
    if matches!(lia_check, SatOutcome::Unsat) {
        return SatOutcome::Unsat;
    }

    // 5. Split on first disjunction `Or(a_1, ..., a_k)`.
    if let Some(didx) = disj_idx {
        let disj = flat.remove(didx);
        if let Formula::Or(options) = disj {
            for opt in options {
                let mut next = flat.clone();
                next.push(opt);
                match check_sat_branch(next, budget) {
                    SatOutcome::Unsat => {}
                    other => return other,
                }
            }
            return SatOutcome::Unsat;
        }
    }

    // 6. All disjunctions resolved! Check congruence closure on `Select(a, i)` and `Uninterp(f, args)`
    //    using the candidate model from Simplex: if the model assigns `idx1 == idx2` while
    //    `Select(a, idx1) != Select(a, idx2)`, inject the Ackermann lemma `idx1 != idx2 || Select(a, idx1) == Select(a, idx2)`!
    if let SatOutcome::Sat(ref model) = lia_check {
        if let Some(lemma) = find_congruence_violation(&pure_atoms, model) {
            let mut next = flat;
            next.push(to_nnf(&lemma));
            return check_sat_branch(next, budget);
        }
    }

    lia_check
}

fn find_first_ite(formulas: &[Formula]) -> Option<(Term, Formula, Term, Term)> {
    for f in formulas {
        if let Some(hit) = find_ite_in_formula(f) {
            return Some(hit);
        }
    }
    None
}

fn find_ite_in_formula(f: &Formula) -> Option<(Term, Formula, Term, Term)> {
    match f {
        Formula::Le(a, b) | Formula::Eq(a, b) => find_ite_in_term(a).or_else(|| find_ite_in_term(b)),
        Formula::Not(x) => find_ite_in_formula(x),
        Formula::And(v) | Formula::Or(v) => v.iter().find_map(find_ite_in_formula),
        _ => None,
    }
}

fn find_ite_in_term(t: &Term) -> Option<(Term, Formula, Term, Term)> {
    match t {
        Term::Ite(c, a, b) => {
            // Prefer innermost ITE first so nested ITEs lift cleanly.
            find_ite_in_formula(c)
                .or_else(|| find_ite_in_term(a))
                .or_else(|| find_ite_in_term(b))
                .or_else(|| Some((t.clone(), c.as_ref().clone(), a.as_ref().clone(), b.as_ref().clone())))
        }
        Term::Lin { terms, .. } => terms.keys().find_map(find_ite_in_term),
        Term::Select(a, i) => find_ite_in_term(a).or_else(|| find_ite_in_term(i)),
        Term::Store(a, i, v) => find_ite_in_term(a)
            .or_else(|| find_ite_in_term(i))
            .or_else(|| find_ite_in_term(v)),
        Term::Sum { arr, lo, hi } => find_ite_in_term(arr)
            .or_else(|| find_ite_in_term(lo))
            .or_else(|| find_ite_in_term(hi)),
        Term::Uninterp(_, args) => args.iter().find_map(find_ite_in_term),
        _ => None,
    }
}

fn find_first_select_store(formulas: &[Formula]) -> Option<(Term, Term, Term, Term, Term)> {
    for f in formulas {
        if let Some(hit) = find_ss_in_formula(f) {
            return Some(hit);
        }
    }
    None
}

fn find_ss_in_formula(f: &Formula) -> Option<(Term, Term, Term, Term, Term)> {
    match f {
        Formula::Le(a, b) | Formula::Eq(a, b) => find_ss_in_term(a).or_else(|| find_ss_in_term(b)),
        Formula::Not(x) => find_ss_in_formula(x),
        Formula::And(v) | Formula::Or(v) => v.iter().find_map(find_ss_in_formula),
        _ => None,
    }
}

fn find_ss_in_term(t: &Term) -> Option<(Term, Term, Term, Term, Term)> {
    match t {
        Term::Select(a, j) => {
            if let Some(inner) = find_ss_in_term(j) {
                return Some(inner);
            }
            if let Term::Store(base, i, v) = a.as_ref() {
                return Some((
                    t.clone(),
                    base.as_ref().clone(),
                    i.as_ref().clone(),
                    v.as_ref().clone(),
                    j.as_ref().clone(),
                ));
            }
            find_ss_in_term(a)
        }
        Term::Lin { terms, .. } => terms.keys().find_map(find_ss_in_term),
        Term::Store(a, i, v) => find_ss_in_term(a)
            .or_else(|| find_ss_in_term(i))
            .or_else(|| find_ss_in_term(v)),
        Term::Sum { arr, lo, hi } => find_ss_in_term(arr)
            .or_else(|| find_ss_in_term(lo))
            .or_else(|| find_ss_in_term(hi)),
        Term::Uninterp(_, args) => args.iter().find_map(find_ss_in_term),
        _ => None,
    }
}

/// Solve a pure conjunction of linear arithmetic constraints using General Simplex + B&B.
fn solve_pure_atoms(atoms: &[Formula]) -> SatOutcome {
    let mut atom_to_id: BTreeMap<Term, usize> = BTreeMap::new();
    let mut id_to_name: Vec<String> = Vec::new();
    let mut constraints = Vec::new();

    let mut intern = |t: &Term| -> usize {
        if let Some(&id) = atom_to_id.get(t) {
            return id;
        }
        let id = id_to_name.len();
        let label = match t {
            Term::Var(s) => s.clone(),
            other => format!("{other:?}"),
        };
        atom_to_id.insert(t.clone(), id);
        id_to_name.push(label);
        id
    };

    for f in atoms {
        let (lhs, is_eq) = match f {
            Formula::Le(a, b) => (Term::sub(a.clone(), b.clone()), false),
            Formula::Eq(a, b) => (Term::sub(a.clone(), b.clone()), true),
            _ => continue,
        };
        let mut coeffs = Vec::new();
        let rhs;
        match &lhs {
            Term::Const(c) => {
                let ok = if is_eq { *c == 0 } else { *c <= 0 };
                if !ok {
                    return SatOutcome::Unsat;
                }
                continue;
            }
            Term::Lin { terms, constant } => {
                rhs = -*constant;
                for (t, &coef) in terms {
                    let id = intern(t);
                    coeffs.push((id, coef));
                }
            }
            other => {
                rhs = 0;
                let id = intern(other);
                coeffs.push((id, 1));
            }
        }
        constraints.push(LinConstraint { coeffs, rhs, is_eq });
    }

    match solve_lia(id_to_name.len(), &constraints, 256) {
        LiaResult::Unsat => SatOutcome::Unsat,
        LiaResult::Unknown => SatOutcome::Unknown("LIA branch-and-bound limit reached".into()),
        LiaResult::Sat(vals) => {
            let mut model = BTreeMap::new();
            for (name, v) in id_to_name.into_iter().zip(vals.into_iter()) {
                if let Some(i) = v.to_i128() {
                    model.insert(name, i);
                }
            }
            SatOutcome::Sat(model)
        }
    }
}

/// Detect any pair `Select(a, i1)` & `Select(a, i2)` (or `Uninterp(f, args1)` & `Uninterp(f, args2)`)
/// whose arguments evaluate equal in `model` while their results differ -> emit Ackermann congruence lemma!
fn find_congruence_violation(atoms: &[Formula], model: &BTreeMap<String, i128>) -> Option<Formula> {
    let mut selects: Vec<(Term, Term, Term)> = Vec::new(); // (full_term, arr, idx)
    for f in atoms {
        match f {
            Formula::Le(a, b) | Formula::Eq(a, b) => {
                collect_selects(a, &mut selects);
                collect_selects(b, &mut selects);
            }
            _ => {}
        }
    }
    for i in 0..selects.len() {
        for j in (i + 1)..selects.len() {
            let (t1, a1, idx1) = &selects[i];
            let (t2, a2, idx2) = &selects[j];
            if a1 != a2 || idx1 == idx2 {
                continue;
            }
            let v_idx1 = eval_term_model(idx1, model);
            let v_idx2 = eval_term_model(idx2, model);
            let v_t1 = eval_term_model(t1, model);
            let v_t2 = eval_term_model(t2, model);
            if v_idx1 == v_idx2 && v_t1 != v_t2 {
                return Some(Formula::implies(
                    Formula::eq(idx1.clone(), idx2.clone()),
                    Formula::eq(t1.clone(), t2.clone()),
                ));
            }
        }
    }
    None
}

fn collect_selects(t: &Term, out: &mut Vec<(Term, Term, Term)>) {
    match t {
        Term::Select(a, i) => {
            if !out.iter().any(|(ft, _, _)| ft == t) {
                out.push((t.clone(), a.as_ref().clone(), i.as_ref().clone()));
            }
            collect_selects(a, out);
            collect_selects(i, out);
        }
        Term::Lin { terms, .. } => {
            for sub in terms.keys() {
                collect_selects(sub, out);
            }
        }
        _ => {}
    }
}

fn eval_term_model(t: &Term, model: &BTreeMap<String, i128>) -> i128 {
    match t {
        Term::Const(c) => *c,
        Term::Var(s) => model.get(s).copied().unwrap_or(0),
        Term::Lin { terms, constant } => {
            let mut sum = *constant;
            for (sub, &coef) in terms {
                sum = sum.saturating_add(coef.saturating_mul(eval_term_model(sub, model)));
            }
            sum
        }
        other => {
            let key = format!("{other:?}");
            model.get(&key).copied().unwrap_or(0)
        }
    }
}

/// Format a counterexample model into user-visible `CexVal` entries (skipping internal `__` symbols).
pub fn filter_user_model(model: &BTreeMap<String, i128>) -> Vec<(String, BigInt)> {
    model
        .iter()
        .filter(|(k, _)| {
            !k.starts_with("__")
                && !k.contains("Select(")
                && !k.contains("Store(")
                && !k.contains("Sum {")
                && !k.contains("Uninterp(")
        })
        .take(8)
        .map(|(k, &v)| (k.clone(), BigInt::from_i128(v)))
        .collect()
}
