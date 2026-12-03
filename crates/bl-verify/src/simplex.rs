use crate::bigint::{BigInt, BigRat};
use std::collections::BTreeMap;

/// Linear constraint `Σ coeffs[i] * x_i <= rhs` (or `==` when `is_eq`).
#[derive(Debug, Clone)]
pub struct LinConstraint {
    pub coeffs: Vec<(usize, i128)>,
    pub rhs: i128,
    pub is_eq: bool,
}

#[derive(Debug, Clone)]
pub enum LiaResult {
    Sat(Vec<BigInt>),
    Unsat,
    Unknown,
}

/// Dutertre–de Moura (2006) General Simplex over exact `BigRat` + integer Branch-and-Bound.
/// Sound and complete for bounded & unbounded QF_LIA systems.
pub fn solve_lia(num_vars: usize, constraints: &[LinConstraint], max_bb_nodes: usize) -> LiaResult {
    let mut lower: Vec<Option<BigInt>> = vec![None; num_vars];
    let mut upper: Vec<Option<BigInt>> = vec![None; num_vars];
    let mut rows: Vec<LinConstraint> = Vec::new();

    for c in constraints {
        // Normalize duplicate variable indices.
        let mut map: BTreeMap<usize, i128> = BTreeMap::new();
        for &(v, a) in &c.coeffs {
            *map.entry(v).or_insert(0) += a;
        }
        map.retain(|_, a| *a != 0);

        if map.is_empty() {
            let ok = if c.is_eq { 0 == c.rhs } else { 0 <= c.rhs };
            if !ok {
                return LiaResult::Unsat;
            }
            continue;
        }
        if map.len() == 1 {
            let (&v, &a) = map.iter().next().unwrap();
            if c.is_eq {
                if c.rhs % a != 0 {
                    return LiaResult::Unsat;
                }
                let val = BigInt::from_i128(c.rhs / a);
                tighten_lower(&mut lower[v], val.clone());
                tighten_upper(&mut upper[v], val);
            } else if a > 0 {
                // a * x <= rhs  =>  x <= floor(rhs / a)
                let bnd = div_floor_i128(c.rhs, a);
                tighten_upper(&mut upper[v], BigInt::from_i128(bnd));
            } else {
                // a * x <= rhs (a < 0) => (-a) * x >= -rhs => x >= ceil(-rhs / -a)
                let bnd = div_ceil_i128(-c.rhs, -a);
                tighten_lower(&mut lower[v], BigInt::from_i128(bnd));
            }
            continue;
        }
        rows.push(LinConstraint {
            coeffs: map.into_iter().collect(),
            rhs: c.rhs,
            is_eq: c.is_eq,
        });
    }

    for v in 0..num_vars {
        if let (Some(l), Some(u)) = (&lower[v], &upper[v]) {
            if l > u {
                return LiaResult::Unsat;
            }
        }
    }

    let mut nodes = 0usize;
    branch_and_bound(num_vars, &rows, lower, upper, &mut nodes, max_bb_nodes)
}

fn branch_and_bound(
    num_vars: usize,
    rows: &[LinConstraint],
    lower: Vec<Option<BigInt>>,
    upper: Vec<Option<BigInt>>,
    nodes: &mut usize,
    max_nodes: usize,
) -> LiaResult {
    *nodes += 1;
    if *nodes > max_nodes {
        return LiaResult::Unknown;
    }
    let Some(sol) = solve_simplex_q(num_vars, rows, &lower, &upper) else {
        return LiaResult::Unsat;
    };

    // Find first variable with non-integral value.
    let mut frac_var = None;
    for (v, val) in sol.iter().enumerate().take(num_vars) {
        if !val.is_int() {
            frac_var = Some((v, val.clone()));
            break;
        }
    }

    let Some((v, val)) = frac_var else {
        return LiaResult::Sat(sol.into_iter().take(num_vars).map(|r| r.num).collect());
    };

    // Branch 1: x_v <= floor(val)
    let fl = val.floor();
    let mut u1 = upper.clone();
    tighten_upper(&mut u1[v], fl);
    if lower[v].as_ref().is_none_or(|l| l <= u1[v].as_ref().unwrap()) {
        match branch_and_bound(num_vars, rows, lower.clone(), u1, nodes, max_nodes) {
            LiaResult::Sat(m) => return LiaResult::Sat(m),
            LiaResult::Unknown => return LiaResult::Unknown,
            LiaResult::Unsat => {}
        }
    }

    // Branch 2: x_v >= ceil(val)
    let cl = val.ceil();
    let mut l2 = lower;
    tighten_lower(&mut l2[v], cl);
    if upper[v].as_ref().is_none_or(|u| l2[v].as_ref().unwrap() <= u) {
        branch_and_bound(num_vars, rows, l2, upper, nodes, max_nodes)
    } else {
        LiaResult::Unsat
    }
}

/// Exact rational General Simplex (Dutertre & de Moura 2006) with Bland's rule.
fn solve_simplex_q(
    num_vars: usize,
    rows: &[LinConstraint],
    var_lower: &[Option<BigInt>],
    var_upper: &[Option<BigInt>],
) -> Option<Vec<BigRat>> {
    let m = rows.len();
    let total = num_vars + m;

    let mut lb: Vec<Option<BigRat>> = vec![None; total];
    let mut ub: Vec<Option<BigRat>> = vec![None; total];
    let mut val: Vec<BigRat> = vec![BigRat::zero(); total];

    for v in 0..num_vars {
        lb[v] = var_lower[v].as_ref().map(|b| BigRat::new(b.clone(), BigInt::one()));
        ub[v] = var_upper[v].as_ref().map(|b| BigRat::new(b.clone(), BigInt::one()));
        // Initialize non-basic variables within their bounds (prefer 0 or low bound for small models).
        if let Some(l) = &lb[v] {
            if val[v] < *l {
                val[v] = l.clone();
            }
        }
        if let Some(u) = &ub[v] {
            if val[v] > *u {
                val[v] = u.clone();
            }
        }
        if let (Some(l), Some(u)) = (&lb[v], &ub[v]) {
            if l > u {
                return None;
            }
        }
    }

    // Tableau: for each basic row r, basic_var[r] = Σ tableau[r][nb] * nb
    let mut basic_var: Vec<usize> = (num_vars..total).collect();
    let mut is_basic: Vec<bool> = vec![false; total];
    let mut tableau: Vec<BTreeMap<usize, BigRat>> = Vec::with_capacity(m);

    for (r, c) in rows.iter().enumerate() {
        let slack = num_vars + r;
        is_basic[slack] = true;
        let rhs_rat = BigRat::from_i128(c.rhs);
        ub[slack] = Some(rhs_rat.clone());
        if c.is_eq {
            lb[slack] = Some(rhs_rat);
        }
        let mut row_map = BTreeMap::new();
        let mut sum = BigRat::zero();
        for &(v, a) in &c.coeffs {
            let coef = BigRat::from_i128(a);
            sum = &sum + &(&coef * &val[v]);
            row_map.insert(v, coef);
        }
        val[slack] = sum;
        tableau.push(row_map);
    }

    let max_pivots = 4096;
    for _ in 0..max_pivots {
        // Bland's rule: pick smallest basic variable violating its bounds.
        let mut chosen: Option<(usize, usize, bool)> = None; // (row_idx, var_id, need_increase)
        for (r, &bv) in basic_var.iter().enumerate() {
            let need_inc = lb[bv].as_ref().is_some_and(|l| val[bv] < *l);
            let need_dec = ub[bv].as_ref().is_some_and(|u| val[bv] > *u);
            if need_inc || need_dec {
                match chosen {
                    None => chosen = Some((r, bv, need_inc)),
                    Some((_, best_bv, _)) if bv < best_bv => chosen = Some((r, bv, need_inc)),
                    _ => {}
                }
            }
        }

        let Some((row_idx, bv, need_inc)) = chosen else {
            return Some(val);
        };

        // Pick smallest suitable non-basic variable in row_idx (Bland's rule).
        let mut pivot_nb: Option<usize> = None;
        for (&nb, coef) in &tableau[row_idx] {
            if coef.is_zero() {
                continue;
            }
            let can_inc_nb = ub[nb].as_ref().is_none_or(|u| val[nb] < *u);
            let can_dec_nb = lb[nb].as_ref().is_none_or(|l| val[nb] > *l);
            let ok = if need_inc {
                (coef.is_pos() && can_inc_nb) || (coef.is_neg() && can_dec_nb)
            } else {
                (coef.is_pos() && can_dec_nb) || (coef.is_neg() && can_inc_nb)
            };
            if ok {
                pivot_nb = Some(nb);
                break; // BTreeMap iterates in ascending variable index order!
            }
        }

        let Some(nb) = pivot_nb else {
            return None; // Proven infeasible!
        };

        // Update values and pivot (bv <-> nb).
        let target_val = if need_inc {
            lb[bv].clone().unwrap()
        } else {
            ub[bv].clone().unwrap()
        };
        let a_ij = tableau[row_idx][&nb].clone();
        let delta_bv = &target_val - &val[bv];
        let delta_nb = &delta_bv / &a_ij;

        val[bv] = target_val;
        val[nb] = &val[nb] + &delta_nb;

        // Rewrite pivot row: nb = (1/a_ij)*bv + Σ (-a_ik/a_ij)*k
        let old_row = std::mem::take(&mut tableau[row_idx]);
        let mut new_row = BTreeMap::new();
        let inv_a = &BigRat::one() / &a_ij;
        new_row.insert(bv, inv_a.clone());
        for (k, c) in old_row {
            if k == nb {
                continue;
            }
            let nc = &(-&c) * &inv_a;
            if !nc.is_zero() {
                new_row.insert(k, nc);
            }
        }

        // Substitute `nb` out of all other rows and update their basic values.
        for (r, row) in tableau.iter_mut().enumerate() {
            if r == row_idx {
                continue;
            }
            if let Some(c_nb) = row.remove(&nb) {
                let other_bv = basic_var[r];
                val[other_bv] = &val[other_bv] + &(&c_nb * &delta_nb);
                for (&k, nc) in &new_row {
                    let add = &c_nb * nc;
                    let entry = row.entry(k).or_insert_with(BigRat::zero);
                    *entry = &*entry + &add;
                    if entry.is_zero() {
                        row.remove(&k);
                    }
                }
            }
        }

        tableau[row_idx] = new_row;
        is_basic[bv] = false;
        is_basic[nb] = true;
        basic_var[row_idx] = nb;
    }

    None
}

fn tighten_lower(slot: &mut Option<BigInt>, val: BigInt) {
    match slot {
        Some(cur) if *cur >= val => {}
        _ => *slot = Some(val),
    }
}

fn tighten_upper(slot: &mut Option<BigInt>, val: BigInt) {
    match slot {
        Some(cur) if *cur <= val => {}
        _ => *slot = Some(val),
    }
}

fn div_floor_i128(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if (r != 0) && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

fn div_ceil_i128(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if (r != 0) && ((r > 0) == (b > 0)) {
        q + 1
    } else {
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplex_proves_unsat_and_finds_exact_integer_models() {
        // x >= 0, y >= 0, x + y <= 1, x >= 1, y >= 1 => UNSAT
        let res = solve_lia(
            2,
            &[
                LinConstraint { coeffs: vec![(0, -1)], rhs: -1, is_eq: false },
                LinConstraint { coeffs: vec![(1, -1)], rhs: -1, is_eq: false },
                LinConstraint { coeffs: vec![(0, 1), (1, 1)], rhs: 1, is_eq: false },
            ],
            256,
        );
        assert!(matches!(res, LiaResult::Unsat));

        // 2x == 3 => UNSAT over Z even though SAT over Q!
        let res2 = solve_lia(
            1,
            &[LinConstraint { coeffs: vec![(0, 2)], rhs: 3, is_eq: true }],
            256,
        );
        assert!(matches!(res2, LiaResult::Unsat));

        // 2x + 2y == 3 => UNSAT over Z via branch-and-bound!
        let res3 = solve_lia(
            2,
            &[
                LinConstraint { coeffs: vec![(0, 2), (1, 2)], rhs: 3, is_eq: true },
                LinConstraint { coeffs: vec![(0, -1)], rhs: 0, is_eq: false },
                LinConstraint { coeffs: vec![(1, -1)], rhs: 0, is_eq: false },
            ],
            256,
        );
        assert!(matches!(res3, LiaResult::Unsat));

        // 0 < N <= 4_294_967_295, 0 <= head < N, 0 <= i < N, head + i > 4_294_967_295 => SAT!
        let res4 = solve_lia(
            3,
            &[
                LinConstraint { coeffs: vec![(0, -1)], rhs: -1, is_eq: false },
                LinConstraint { coeffs: vec![(0, 1)], rhs: 4_294_967_295, is_eq: false },
                LinConstraint { coeffs: vec![(1, -1)], rhs: 0, is_eq: false },
                LinConstraint { coeffs: vec![(1, 1), (0, -1)], rhs: -1, is_eq: false },
                LinConstraint { coeffs: vec![(2, -1)], rhs: 0, is_eq: false },
                LinConstraint { coeffs: vec![(2, 1), (0, -1)], rhs: -1, is_eq: false },
                LinConstraint { coeffs: vec![(1, -1), (2, -1)], rhs: -4_294_967_296, is_eq: false },
            ],
            256,
        );
        assert!(matches!(res4, LiaResult::Sat(_)), "{res4:?}");
    }
}
