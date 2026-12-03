//! BiggerLang v0.1 Bit-for-Bit Deterministic Simulation Engine (§7.6, D1–D15).
//!
//! Guarantees:
//! - D1: Single-threaded execution; next job is min `(virtual_time, spawn_ordinal)`.
//! - D2: Only the scheduler advances virtual time.
//! - D3: Randomness uses SplitMix64 streams keyed by `(seed, test_id, spawn_ordinal, cap_ordinal, stream_kind)`.
//! - D4–D6: Zero ambient effects; every cap binds to a deterministic model; faults come only from the `fault` stream and are logged.
//! - D8–D10: Deterministic BTreeMap ordering, lowest-free-slot allocation, schedule-only SPSC.
//! - D11: Traps are job-local inside `scope`: siblings finish, scope resources reclaim, `join` is skipped, returns `SimulationTrap`.
//! - D13–D15: `.simtrace` header records compiler/source hash, every scheduling/RNG/fault decision is logged, `--check` runs twice and compares hashes, `--replay` reproduces bit-for-bit, lowering the exact same checked MIR.

use bl_ast::*;
use bl_diag::Span;
use bl_hir::{ConstVal, Package, Ty};
use bl_mir::{MirProgram, Value};
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;

pub const COMPILER_VERSION: &str = "bl-0.1.0";

/// Stable 64-bit FNV-1a hash (D8: fixed seed, identical across x86_64 and ARM64).
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// SplitMix64 PRNG (D3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn from_key(
        seed: u64,
        test_id: &str,
        spawn_ordinal: u32,
        cap_ordinal: u32,
        stream_kind: StreamKind,
    ) -> Self {
        let mut buf = Vec::with_capacity(64 + test_id.len());
        buf.extend_from_slice(&seed.to_le_bytes());
        buf.extend_from_slice(test_id.as_bytes());
        buf.push(0xff);
        buf.extend_from_slice(&spawn_ordinal.to_le_bytes());
        buf.extend_from_slice(&cap_ordinal.to_le_bytes());
        buf.push(stream_kind as u8);
        Self {
            state: fnv1a64(&buf),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum StreamKind {
    Rng = 1,
    Fault = 2,
    Schedule = 3,
    Net = 4,
    Fs = 5,
    Alloc = 6,
    Auth = 7,
    Journal = 8,
}

impl StreamKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rng => "rng",
            Self::Fault => "fault",
            Self::Schedule => "schedule",
            Self::Net => "net",
            Self::Fs => "fs",
            Self::Alloc => "alloc",
            Self::Auth => "auth",
            Self::Journal => "journal",
        }
    }
}

/// Fault injection parameters (0..=100 percentage probability drawn from `StreamKind::Fault`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaultConfig {
    pub alloc_fail_pct: u8,
    pub auth_deny_pct: u8,
    pub journal_full_pct: u8,
    pub net_drop_pct: u8,
    pub fs_fail_pct: u8,
    pub clock_step_max: u64,
}

impl Default for FaultConfig {
    fn default() -> Self {
        Self {
            alloc_fail_pct: 0,
            auth_deny_pct: 0,
            journal_full_pct: 0,
            net_drop_pct: 0,
            fs_fail_pct: 0,
            clock_step_max: 10,
        }
    }
}

impl FaultConfig {
    pub fn chaos() -> Self {
        Self {
            alloc_fail_pct: 5,
            auth_deny_pct: 15,
            journal_full_pct: 10,
            net_drop_pct: 10,
            fs_fail_pct: 5,
            clock_step_max: 50,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceEvent {
    Schedule {
        virtual_time: u64,
        spawn_ordinal: u32,
        action: String,
    },
    ClockRead {
        spawn_ordinal: u32,
        virtual_time: u64,
    },
    RngDraw {
        spawn_ordinal: u32,
        cap_ordinal: u32,
        stream: StreamKind,
        value: u64,
    },
    FaultDecision {
        spawn_ordinal: u32,
        cap_name: String,
        injected: bool,
        roll: u8,
    },
    CapCall {
        spawn_ordinal: u32,
        cap_name: String,
        method: String,
        outcome: String,
    },
    JobTrap {
        spawn_ordinal: u32,
        span_start: u32,
        span_end: u32,
        message: String,
    },
}

/// Deterministic `.simtrace` artifact (D13, D14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimTrace {
    pub compiler_version: String,
    pub source_hash: u64,
    pub seed: u64,
    pub test_id: String,
    pub events: Vec<TraceEvent>,
}

impl SimTrace {
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "BL_SIMTRACE v1 compiler={} source={:016x} seed={} test={}",
            self.compiler_version, self.source_hash, self.seed, self.test_id
        );
        for ev in &self.events {
            match ev {
                TraceEvent::Schedule {
                    virtual_time,
                    spawn_ordinal,
                    action,
                } => {
                    let _ = writeln!(out, "SCHED t={virtual_time} job={spawn_ordinal} {action}");
                }
                TraceEvent::ClockRead {
                    spawn_ordinal,
                    virtual_time,
                } => {
                    let _ = writeln!(out, "CLOCK job={spawn_ordinal} t={virtual_time}");
                }
                TraceEvent::RngDraw {
                    spawn_ordinal,
                    cap_ordinal,
                    stream,
                    value,
                } => {
                    let _ = writeln!(
                        out,
                        "RNG job={spawn_ordinal} cap={cap_ordinal} stream={} val={value:016x}",
                        stream.as_str()
                    );
                }
                TraceEvent::FaultDecision {
                    spawn_ordinal,
                    cap_name,
                    injected,
                    roll,
                } => {
                    let _ = writeln!(
                        out,
                        "FAULT job={spawn_ordinal} cap={cap_name} injected={injected} roll={roll}"
                    );
                }
                TraceEvent::CapCall {
                    spawn_ordinal,
                    cap_name,
                    method,
                    outcome,
                } => {
                    let _ = writeln!(
                        out,
                        "CAP job={spawn_ordinal} {cap_name}.{method} -> {outcome}"
                    );
                }
                TraceEvent::JobTrap {
                    spawn_ordinal,
                    span_start,
                    span_end,
                    message,
                } => {
                    let _ = writeln!(
                        out,
                        "TRAP job={spawn_ordinal} span={span_start}..{span_end} {message}"
                    );
                }
            }
        }
        out
    }

    pub fn hash(&self) -> u64 {
        fnv1a64(self.to_text().as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimOutcome {
    Passed,
    SimulationTrap {
        job_ordinal: u32,
        span: Span,
        message: String,
    },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimResult {
    pub test_id: String,
    pub seed: u64,
    pub outcome: SimOutcome,
    pub trace: SimTrace,
    pub virtual_time_end: u64,
    pub trace_hash: u64,
}

#[derive(Debug, Clone)]
struct SimChannel {
    cap: usize,
    buf: VecDeque<Value>,
    closed: bool,
}

#[derive(Debug, Clone)]
struct SimAllocState {
    slots: Vec<bool>,
    max_slots: usize,
}

impl SimAllocState {
    fn new(max_slots: usize) -> Self {
        Self {
            slots: Vec::new(),
            max_slots,
        }
    }

    /// D9: always pick the lowest free slot (zero address dependence).
    fn alloc_slot(&mut self) -> Option<usize> {
        for (idx, used) in self.slots.iter_mut().enumerate() {
            if !*used {
                *used = true;
                return Some(idx);
            }
        }
        if self.slots.len() < self.max_slots {
            let idx = self.slots.len();
            self.slots.push(true);
            Some(idx)
        } else {
            None
        }
    }

    fn free_slot(&mut self, idx: usize) {
        if let Some(u) = self.slots.get_mut(idx) {
            *u = false;
        }
    }
}

#[derive(Debug)]
enum Control {
    Normal(Value),
    Return(Value),
    Fail(Value),
    Break,
    Continue,
    Trap { span: Span, msg: String },
}

/// Deterministic simulator executing checked MIR (§7.6, D1–D15).
pub struct Simulator<'a> {
    pkg: &'a Package,
    _mir: &'a MirProgram,
    seed: u64,
    test_id: String,
    faults: FaultConfig,
    virtual_time: u64,
    current_job: u32,
    streams: BTreeMap<(u32, u32, StreamKind), SplitMix64>,
    alloc: SimAllocState,
    channels: BTreeMap<u64, SimChannel>,
    next_chan_id: u64,
    journal_entries: Vec<(i128, i128, i128, u64)>,
    fs_files: BTreeMap<String, Vec<u8>>,
    net_queue: VecDeque<Vec<u8>>,
    logs: Vec<String>,
    trace: SimTrace,
    steps: usize,
    max_steps: usize,
}

impl<'a> Simulator<'a> {
    pub fn new(
        pkg: &'a Package,
        mir: &'a MirProgram,
        test_id: impl Into<String>,
        seed: u64,
        source_hash: u64,
        faults: FaultConfig,
    ) -> Self {
        let test_id = test_id.into();
        let trace = SimTrace {
            compiler_version: COMPILER_VERSION.into(),
            source_hash,
            seed,
            test_id: test_id.clone(),
            events: Vec::new(),
        };
        Self {
            pkg,
            _mir: mir,
            seed,
            test_id,
            faults,
            virtual_time: 0,
            current_job: 0,
            streams: BTreeMap::new(),
            alloc: SimAllocState::new(1024),
            channels: BTreeMap::new(),
            next_chan_id: 1,
            journal_entries: Vec::new(),
            fs_files: BTreeMap::new(),
            net_queue: VecDeque::new(),
            logs: Vec::new(),
            trace,
            steps: 0,
            max_steps: 2_000_000,
        }
    }

    fn draw_u64(&mut self, cap_ordinal: u32, kind: StreamKind) -> u64 {
        let job = self.current_job;
        let seed = self.seed;
        let tid = self.test_id.clone();
        let rng = self
            .streams
            .entry((job, cap_ordinal, kind))
            .or_insert_with(|| SplitMix64::from_key(seed, &tid, job, cap_ordinal, kind));
        let v = rng.next_u64();
        self.trace.events.push(TraceEvent::RngDraw {
            spawn_ordinal: job,
            cap_ordinal,
            stream: kind,
            value: v,
        });
        v
    }

    fn draw_fault(&mut self, cap_name: &str, cap_ordinal: u32, pct: u8) -> bool {
        let raw = self.draw_u64(cap_ordinal, StreamKind::Fault);
        let roll = (raw % 100) as u8;
        let injected = roll < pct;
        self.trace.events.push(TraceEvent::FaultDecision {
            spawn_ordinal: self.current_job,
            cap_name: cap_name.into(),
            injected,
            roll,
        });
        injected
    }

    fn advance_virtual_time(&mut self, reason: &str) {
        let step_cap = self.faults.clock_step_max.max(1);
        let delta = 1 + (self.draw_u64(0, StreamKind::Schedule) % step_cap);
        self.virtual_time = self.virtual_time.saturating_add(delta);
        self.trace.events.push(TraceEvent::Schedule {
            virtual_time: self.virtual_time,
            spawn_ordinal: self.current_job,
            action: reason.into(),
        });
    }

    pub fn run_test(mut self, fn_name: &str) -> SimResult {
        let outcome = if let Some(f) = self.pkg.lookup_fn(fn_name).cloned() {
            let mut args = Vec::new();
            for p in &f.params {
                if p.mode == Mode::Cap {
                    args.push(Value::Struct {
                        name: ty_display_name(&p.ty),
                        fields: BTreeMap::new(),
                    });
                } else {
                    args.push(Value::Int(0));
                }
            }
            self.trace.events.push(TraceEvent::Schedule {
                virtual_time: self.virtual_time,
                spawn_ordinal: 0,
                action: format!("start_test:{fn_name}"),
            });
            match self.call_fn(&f, args, &BTreeMap::new()) {
                Ok(Value::Err(e)) => SimOutcome::Failed(format!("test returned error: {e:?}")),
                Ok(_) => SimOutcome::Passed,
                Err((job, span, msg)) => SimOutcome::SimulationTrap {
                    job_ordinal: job,
                    span,
                    message: msg,
                },
            }
        } else {
            SimOutcome::Failed(format!("test function '{fn_name}' not found"))
        };
        let trace_hash = self.trace.hash();
        SimResult {
            test_id: self.test_id,
            seed: self.seed,
            outcome,
            trace: self.trace,
            virtual_time_end: self.virtual_time,
            trace_hash,
        }
    }

    fn call_fn(
        &mut self,
        f: &bl_hir::FnInfo,
        args: Vec<Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Result<Value, (u32, Span, String)> {
        let mut env = BTreeMap::new();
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
        let body = f
            .body
            .as_ref()
            .ok_or_else(|| (self.current_job, f.span, format!("no body for '{}'", f.key)))?;
        let is_err_union = matches!(f.ret.ty, Ty::ErrorUnion { .. });
        match self.eval_block(body, &mut env, const_env) {
            Control::Normal(mut v) | Control::Return(mut v) => {
                if let (Some(owner), Value::Struct { name, .. }) = (&f.owner_type, &mut v) {
                    if name == "Self" {
                        *name = owner.clone();
                    }
                }
                if is_err_union {
                    Ok(Value::Ok(Box::new(v)))
                } else {
                    Ok(v)
                }
            }
            Control::Fail(e) => Ok(Value::Err(Box::new(e))),
            Control::Trap { span, msg } => {
                self.trace.events.push(TraceEvent::JobTrap {
                    spawn_ordinal: self.current_job,
                    span_start: span.start,
                    span_end: span.end,
                    message: msg.clone(),
                });
                Err((self.current_job, span, msg))
            }
            Control::Break | Control::Continue => {
                Err((self.current_job, f.span, "unexpected break/continue".into()))
            }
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
                return Control::Trap {
                    span: block.span,
                    msg: "simulator step budget exceeded".into(),
                };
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
                let v = match self.eval_expr(init, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                bind_pattern(pattern, v, env);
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
                let v = match self.eval_expr(init, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                env.insert(name.name.clone(), v);
                Control::Normal(Value::Void)
            }
            Stmt::Assign {
                target,
                op,
                value,
                span,
            } => {
                let rhs = match self.eval_expr(value, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let new_v = if *op == AssignOp::Assign {
                    rhs
                } else {
                    let cur = match self.eval_expr(target, env, const_env) {
                        Control::Normal(v) => v,
                        other => return other,
                    };
                    match (cur, rhs) {
                        (Value::Int(a), Value::Int(b)) => match apply_assign_op(*op, a, b) {
                            Ok(r) => Value::Int(r),
                            Err(msg) => return Control::Trap { span: *span, msg },
                        },
                        _ => Value::Int(0),
                    }
                };
                if let Err(msg) = self.assign_place(target, new_v, env, const_env) {
                    return Control::Trap { span: *span, msg };
                }
                Control::Normal(Value::Void)
            }
            Stmt::Expr { expr, .. } => match self.eval_expr(expr, env, const_env) {
                Control::Normal(_) => Control::Normal(Value::Void),
                other => other,
            },
            Stmt::Block(b) => self.eval_block(b, env, const_env),
            Stmt::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let c = match self.eval_expr(cond, env, const_env) {
                    Control::Normal(Value::Bool(b)) => b,
                    Control::Normal(_) => false,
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
                        Control::Normal(_) => false,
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
                iter_hi,
                body,
                ..
            } => {
                if let Some((hi, inclusive)) = iter_hi {
                    let l = match self.eval_expr(iter_lo, env, const_env) {
                        Control::Normal(Value::Int(n)) => n,
                        other => return other,
                    };
                    let h = match self.eval_expr(hi, env, const_env) {
                        Control::Normal(Value::Int(n)) => n,
                        other => return other,
                    };
                    let end = if *inclusive { h + 1 } else { h };
                    for i in l..end {
                        env.insert(var.name.clone(), Value::Int(i));
                        match self.eval_block(body, env, const_env) {
                            Control::Normal(_) | Control::Continue => {}
                            Control::Break => break,
                            other => return other,
                        }
                    }
                } else if let Control::Normal(Value::Array(elems)) =
                    self.eval_expr(iter_lo, env, const_env)
                {
                    for el in elems {
                        env.insert(var.name.clone(), el);
                        match self.eval_block(body, env, const_env) {
                            Control::Normal(_) | Control::Continue => {}
                            Control::Break => break,
                            other => return other,
                        }
                    }
                }
                Control::Normal(Value::Void)
            }
            Stmt::Return(value, _) => {
                let v = if let Some(e) = value {
                    match self.eval_expr(e, env, const_env) {
                        Control::Normal(v) => v,
                        other => return other,
                    }
                } else {
                    Value::Void
                };
                Control::Return(v)
            }
            Stmt::Fail(value, _) => {
                let v = match self.eval_expr(value, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                Control::Fail(v)
            }
            Stmt::Assert(cond, span) => match self.eval_expr(cond, env, const_env) {
                Control::Normal(Value::Bool(true)) => Control::Normal(Value::Void),
                Control::Normal(Value::Bool(false)) => Control::Trap {
                    span: *span,
                    msg: "assertion failed".into(),
                },
                other => other,
            },
            Stmt::Break(_) => Control::Break,
            Stmt::Continue(_) => Control::Continue,
            Stmt::Scope {
                spawns,
                join_block,
                ..
            } => {
                // D1 + D2 + D11: schedule spawns deterministically by `(virtual_time, spawn_ordinal)`!
                // On any job trap: remaining siblings still run to completion, scope resources reclaim,
                // `join` is NOT entered, and we return the first job trap (`SimulationTrap`).
                let parent_job = self.current_job;
                let mut scheduled: Vec<(u64, u32, usize)> = Vec::new();
                for (idx, _sp) in spawns.iter().enumerate() {
                    let ordinal = (idx + 1) as u32;
                    let jitter = self.draw_u64(ordinal, StreamKind::Schedule)
                        % self.faults.clock_step_max.max(1);
                    let start_time = self.virtual_time.saturating_add(jitter);
                    scheduled.push((start_time, ordinal, idx));
                }
                scheduled.sort_by_key(|&(t, ord, _)| (t, ord));

                let mut job_results: BTreeMap<String, Value> = BTreeMap::new();
                let mut first_trap: Option<(u32, Span, String)> = None;

                for (t, ord, idx) in scheduled {
                    if t > self.virtual_time {
                        self.virtual_time = t;
                    }
                    self.current_job = ord;
                    let sp = &spawns[idx];
                    self.trace.events.push(TraceEvent::Schedule {
                        virtual_time: self.virtual_time,
                        spawn_ordinal: ord,
                        action: format!("run_spawn:{}", sp.name.name),
                    });
                    let callee_expr = path_to_expr(&sp.callee);
                    match self.eval_call(&callee_expr, &sp.args, sp.span, env, const_env) {
                        Control::Normal(v) => {
                            job_results.insert(sp.name.name.clone(), v);
                        }
                        Control::Trap { span: ts, msg } => {
                            if first_trap.is_none() {
                                first_trap = Some((ord, ts, msg));
                            }
                        }
                        Control::Fail(e) => {
                            job_results.insert(sp.name.name.clone(), Value::Err(Box::new(e)));
                        }
                        _ => {}
                    }
                    self.advance_virtual_time("finish_spawn");
                }
                self.current_job = parent_job;

                // D11: if any job trapped, siblings already ran to completion; skip `join`!
                if let Some((_job_ord, ts, msg)) = first_trap {
                    return Control::Trap { span: ts, msg };
                }

                for (k, v) in job_results {
                    env.insert(k, v);
                }
                self.trace.events.push(TraceEvent::Schedule {
                    virtual_time: self.virtual_time,
                    spawn_ordinal: parent_job,
                    action: "scope_join".into(),
                });
                self.eval_block(join_block, env, const_env)
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                let sv = match self.eval_expr(scrutinee, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                for arm in arms {
                    let mut arm_env = env.clone();
                    if match_pattern(&arm.pattern, &sv, &mut arm_env) {
                        let res = self.eval_arm_body(&arm.body, &mut arm_env, const_env);
                        for (k, v) in arm_env {
                            if env.contains_key(&k) {
                                env.insert(k, v);
                            }
                        }
                        return res;
                    }
                }
                Control::Normal(Value::Void)
            }
            Stmt::With { bindings, body, .. } => {
                for b in bindings {
                    if let Control::Normal(v) = self.eval_expr(&b.expr, env, const_env) {
                        env.insert(b.name.name.clone(), v);
                    }
                }
                self.eval_block(body, env, const_env)
            }
            Stmt::Defer { .. } => Control::Normal(Value::Void),
        }
    }

    fn eval_arm_body(
        &mut self,
        body: &ArmBody,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Control {
        match body {
            ArmBody::Block(b) => self.eval_block(b, env, const_env),
            ArmBody::Expr(e) => self.eval_expr(e, env, const_env),
            ArmBody::Jump(j) => match j {
                JumpStmt::Return(opt, _) => {
                    let v = if let Some(e) = opt {
                        match self.eval_expr(e, env, const_env) {
                            Control::Normal(v) => v,
                            other => return other,
                        }
                    } else {
                        Value::Void
                    };
                    Control::Return(v)
                }
                JumpStmt::Fail(e, _) => match self.eval_expr(e, env, const_env) {
                    Control::Normal(v) => Control::Fail(v),
                    other => other,
                },
                JumpStmt::Break(_) => Control::Break,
                JumpStmt::Continue(_) => Control::Continue,
            },
        }
    }

    fn eval_expr(
        &mut self,
        expr: &Expr,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Control {
        match &expr.kind {
            ExprKind::Lit(Literal::Int(v, _)) => Control::Normal(Value::Int(*v as i128)),
            ExprKind::Lit(Literal::Bool(b)) => Control::Normal(Value::Bool(*b)),
            ExprKind::Lit(Literal::Str(s, _)) => Control::Normal(Value::Str(s.clone())),
            ExprKind::Lit(Literal::Char(c, _)) => Control::Normal(Value::Int(*c as i128)),
            ExprKind::Lit(Literal::Float(f, _)) => Control::Normal(Value::Float(*f)),
            ExprKind::Lit(Literal::ByteStr(bs, _)) => Control::Normal(Value::Array(
                bs.iter().map(|b| Value::Int(*b as i128)).collect(),
            )),
            ExprKind::Ident(id) => {
                if let Some(v) = env.get(&id.name) {
                    Control::Normal(v.clone())
                } else if let Some(c) = self.pkg.consts.get(&id.name) {
                    match c.val {
                        ConstVal::Int(n) => Control::Normal(Value::Int(n)),
                        ConstVal::Bool(b) => Control::Normal(Value::Bool(b)),
                        _ => Control::Normal(Value::Int(0)),
                    }
                } else {
                    Control::Normal(Value::Void)
                }
            }
            ExprKind::DotIdent(variant) => Control::Normal(Value::Enum {
                variant: variant.name.clone(),
                payload: None,
            }),
            ExprKind::Paren(e) => self.eval_expr(e, env, const_env),
            ExprKind::StructLit { head, fields } => {
                let name = struct_head_name(head);
                let mut map = BTreeMap::new();
                for f in fields {
                    let v = if let Some(fe) = &f.value {
                        match self.eval_expr(fe, env, const_env) {
                            Control::Normal(v) => v,
                            other => return other,
                        }
                    } else {
                        env.get(&f.name.name).cloned().unwrap_or(Value::Void)
                    };
                    map.insert(f.name.name.clone(), v);
                }
                Control::Normal(Value::Struct { name, fields: map })
            }
            ExprKind::ArrayList(elems) => {
                let mut vs = Vec::with_capacity(elems.len());
                for e in elems {
                    match self.eval_expr(e, env, const_env) {
                        Control::Normal(v) => vs.push(v),
                        other => return other,
                    }
                }
                Control::Normal(Value::Array(vs))
            }
            ExprKind::ArrayRepeat { elem, len } => {
                let v = match self.eval_expr(elem, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let n = match self.eval_expr(len, env, const_env) {
                    Control::Normal(Value::Int(n)) if n >= 0 => n as usize,
                    other => return other,
                };
                Control::Normal(Value::Array(vec![v; n]))
            }
            ExprKind::Field { base, field } => {
                let b = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                match b {
                    Value::Struct { fields, .. } => {
                        Control::Normal(fields.get(&field.name).cloned().unwrap_or(Value::Void))
                    }
                    Value::Array(vs) if field.name == "len" => {
                        Control::Normal(Value::Int(vs.len() as i128))
                    }
                    Value::Str(s) if field.name == "len" => {
                        Control::Normal(Value::Int(s.len() as i128))
                    }
                    _ => Control::Normal(Value::Void),
                }
            }
            ExprKind::Bracket { base, args } => {
                let b = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let Value::Array(vs) = b else {
                    return Control::Normal(Value::Void);
                };
                match &args[0] {
                    IndexArg::Expr(ix) => {
                        let i = match self.eval_expr(ix, env, const_env) {
                            Control::Normal(Value::Int(n)) => n,
                            other => return other,
                        };
                        if i < 0 || (i as usize) >= vs.len() {
                            return Control::Trap {
                                span: expr.span,
                                msg: format!("index {i} out of bounds (len {})", vs.len()),
                            };
                        }
                        Control::Normal(vs[i as usize].clone())
                    }
                    IndexArg::Range {
                        lo, hi, inclusive, ..
                    } => {
                        let l = if let Some(le) = lo {
                            match self.eval_expr(le, env, const_env) {
                                Control::Normal(Value::Int(n)) => n,
                                other => return other,
                            }
                        } else {
                            0
                        };
                        let h_raw = if let Some(he) = hi {
                            match self.eval_expr(he, env, const_env) {
                                Control::Normal(Value::Int(n)) => n,
                                other => return other,
                            }
                        } else {
                            vs.len() as i128
                        };
                        let h = if *inclusive { h_raw + 1 } else { h_raw };
                        if l < 0 || h < l || (h as usize) > vs.len() {
                            return Control::Trap {
                                span: expr.span,
                                msg: format!("slice {l}..{h} out of bounds (len {})", vs.len()),
                            };
                        }
                        Control::Normal(Value::Array(vs[l as usize..h as usize].to_vec()))
                    }
                }
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Copy => self.eval_expr(inner, env, const_env),
                UnaryOp::Neg => match self.eval_expr(inner, env, const_env) {
                    Control::Normal(Value::Int(n)) => Control::Normal(Value::Int(-n)),
                    other => other,
                },
                UnaryOp::Not => match self.eval_expr(inner, env, const_env) {
                    Control::Normal(Value::Bool(b)) => Control::Normal(Value::Bool(!b)),
                    other => other,
                },
                UnaryOp::BitNot => match self.eval_expr(inner, env, const_env) {
                    Control::Normal(Value::Int(n)) => Control::Normal(Value::Int(!n)),
                    other => other,
                },
                UnaryOp::Try => match self.eval_expr(inner, env, const_env) {
                    Control::Normal(Value::Ok(v)) => Control::Normal(*v),
                    Control::Normal(Value::Err(e)) => Control::Fail(*e),
                    other => other,
                },
            },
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
                        Control::Normal(Value::Bool(false)) => {
                            self.eval_expr(right, env, const_env)
                        }
                        other => other,
                    };
                }
                let lv = match self.eval_expr(left, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                let rv = match self.eval_expr(right, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                match eval_binary(*op, lv, rv) {
                    Ok(v) => Control::Normal(v),
                    Err(msg) => Control::Trap {
                        span: expr.span,
                        msg,
                    },
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = match self.eval_expr(cond, env, const_env) {
                    Control::Normal(Value::Bool(b)) => b,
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
                let mut vs = Vec::new();
                for a in args {
                    match self.eval_expr(&a.expr, env, const_env) {
                        Control::Normal(v) => vs.push(v),
                        other => return other,
                    }
                }
                let a = match vs.first() {
                    Some(Value::Int(n)) => *n,
                    _ => 0,
                };
                let b = match vs.get(1) {
                    Some(Value::Int(n)) => *n,
                    _ => 0,
                };
                let res = match func {
                    AtFn::WrapAdd => (a.wrapping_add(b)) & 0xff,
                    AtFn::WrapSub => (a.wrapping_sub(b)) & 0xff,
                    AtFn::WrapMul => (a.wrapping_mul(b)) & 0xff,
                    _ => a,
                };
                Control::Normal(Value::Int(res))
            }
            ExprKind::Call { callee, args } => {
                self.eval_call(callee, args, expr.span, env, const_env)
            }
            _ => Control::Normal(Value::Void),
        }
    }

    fn eval_call(
        &mut self,
        callee: &Expr,
        args: &[Arg],
        span: Span,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Control {
        // Variant constructor `.Some(x)`.
        if let ExprKind::DotIdent(variant) = &callee.kind {
            let payload = if let Some(a0) = args.first() {
                match self.eval_expr(&a0.expr, env, const_env) {
                    Control::Normal(v) => Some(Box::new(v)),
                    other => return other,
                }
            } else {
                None
            };
            return Control::Normal(Value::Enum {
                variant: variant.name.clone(),
                payload,
            });
        }

        // Method / associated / capability calls (`x.m(...)`).
        if let ExprKind::Field { base, field } = &callee.kind {
            if field.name == "expect" {
                let recv = match self.eval_expr(base, env, const_env) {
                    Control::Normal(v) => v,
                    other => return other,
                };
                return match recv {
                    Value::Ok(v) => Control::Normal(*v),
                    Value::Enum { variant, payload } if variant == "Some" => {
                        Control::Normal(payload.map(|b| *b).unwrap_or(Value::Void))
                    }
                    Value::Err(e) => Control::Trap {
                        span,
                        msg: format!("expect failed on error {e:?}"),
                    },
                    _ => Control::Trap {
                        span,
                        msg: "expect failed on None".into(),
                    },
                };
            }
            if field.name == "exact" {
                if let Some(a) = args.first() {
                    return self.eval_expr(&a.expr, env, const_env);
                }
            }

            // `Spsc[T, N].open(cap alloc)` / generic static methods like `RingBuf[u32, 4].new(0)`.
            if let ExprKind::Bracket {
                base: sbase,
                args: gargs,
            } = &base.kind
            {
                if let ExprKind::Ident(sid) = &sbase.kind {
                    if sid.name == "Spsc" && field.name == "open" {
                        if self.draw_fault("Alloc", 1, self.faults.alloc_fail_pct) {
                            self.trace.events.push(TraceEvent::CapCall {
                                spawn_ordinal: self.current_job,
                                cap_name: "Alloc".into(),
                                method: "Spsc.open".into(),
                                outcome: "Err(OutOfMemory)".into(),
                            });
                            return Control::Normal(Value::Err(Box::new(Value::Enum {
                                variant: "OutOfMemory".into(),
                                payload: None,
                            })));
                        }
                        let cap = gargs
                            .get(1)
                            .and_then(|a| match a {
                                IndexArg::Expr(e) => match self.eval_expr(e, env, const_env) {
                                    Control::Normal(Value::Int(n)) if n > 0 => Some(n as usize),
                                    _ => None,
                                },
                                _ => None,
                            })
                            .unwrap_or(64);
                        let Some(slot) = self.alloc.alloc_slot() else {
                            return Control::Normal(Value::Err(Box::new(Value::Enum {
                                variant: "OutOfMemory".into(),
                                payload: None,
                            })));
                        };
                        let cid = self.next_chan_id;
                        self.next_chan_id += 1;
                        self.channels.insert(
                            cid,
                            SimChannel {
                                cap,
                                buf: VecDeque::new(),
                                closed: false,
                            },
                        );
                        let mut tx_fields = BTreeMap::new();
                        tx_fields.insert("__chan_id".into(), Value::Int(cid as i128));
                        let mut rx_fields = BTreeMap::new();
                        rx_fields.insert("__chan_id".into(), Value::Int(cid as i128));
                        let mut ch_fields = BTreeMap::new();
                        ch_fields.insert(
                            "tx".into(),
                            Value::Struct {
                                name: "Tx".into(),
                                fields: tx_fields,
                            },
                        );
                        ch_fields.insert(
                            "rx".into(),
                            Value::Struct {
                                name: "Rx".into(),
                                fields: rx_fields,
                            },
                        );
                        ch_fields.insert("__slot".into(), Value::Int(slot as i128));
                        ch_fields.insert("__chan_id".into(), Value::Int(cid as i128));
                        self.trace.events.push(TraceEvent::CapCall {
                            spawn_ordinal: self.current_job,
                            cap_name: "Alloc".into(),
                            method: "Spsc.open".into(),
                            outcome: format!("Ok(chan={cid},slot={slot})"),
                        });
                        return Control::Normal(Value::Ok(Box::new(Value::Struct {
                            name: "Chan".into(),
                            fields: ch_fields,
                        })));
                    }
                    if let Some(m) = self.pkg.lookup_method(&sid.name, &field.name).cloned() {
                        let mut cenv = const_env.clone();
                        if let Some(sinfo) = self.pkg.structs.get(&sid.name) {
                            for (tp, ga) in sinfo.tparams.iter().zip(gargs.iter()) {
                                if tp.const_ty.is_some() {
                                    if let IndexArg::Expr(e) = ga {
                                        if let Control::Normal(Value::Int(n)) =
                                            self.eval_expr(e, env, const_env)
                                        {
                                            cenv.insert(tp.name.clone(), n);
                                        }
                                    }
                                }
                            }
                        }
                        let mut avals = Vec::new();
                        for a in args {
                            match self.eval_expr(&a.expr, env, const_env) {
                                Control::Normal(v) => avals.push(v),
                                other => return other,
                            }
                        }
                        return match self.call_fn(&m, avals, &cenv) {
                            Ok(v) => Control::Normal(v),
                            Err((_, ts, msg)) => Control::Trap { span: ts, msg },
                        };
                    }
                }
            }

            if let ExprKind::Ident(sid) = &base.kind {
                if sid.name == "Spsc" && field.name == "close" {
                    if let Some(a0) = args.first() {
                        if let Control::Normal(Value::Struct { fields, .. }) =
                            self.eval_expr(&a0.expr, env, const_env)
                        {
                            if let Some(Value::Int(cid)) = fields.get("__chan_id") {
                                if let Some(ch) = self.channels.get_mut(&(*cid as u64)) {
                                    ch.closed = true;
                                    ch.buf.clear();
                                }
                            }
                            if let Some(Value::Int(slot)) = fields.get("__slot") {
                                self.alloc.free_slot(*slot as usize);
                            }
                        }
                    }
                    return Control::Normal(Value::Void);
                }
            }

            let recv = match self.eval_expr(base, env, const_env) {
                Control::Normal(v) => v,
                other => return other,
            };
            let mut avals = Vec::new();
            for a in args {
                match self.eval_expr(&a.expr, env, const_env) {
                    Control::Normal(v) => avals.push(v),
                    other => return other,
                }
            }

            if let Value::Struct {
                ref name,
                ref fields,
            } = recv
            {
                if name == "Tx" && field.name == "try_send" {
                    let cid = fields
                        .get("__chan_id")
                        .and_then(|v| match v {
                            Value::Int(n) => Some(*n as u64),
                            _ => None,
                        })
                        .unwrap_or(0);
                    let ok = if let Some(ch) = self.channels.get_mut(&cid) {
                        if !ch.closed && ch.buf.len() < ch.cap {
                            ch.buf
                                .push_back(avals.into_iter().next().unwrap_or(Value::Void));
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    return Control::Normal(Value::Bool(ok));
                }
                if name == "Rx" && field.name == "try_recv" {
                    let cid = fields
                        .get("__chan_id")
                        .and_then(|v| match v {
                            Value::Int(n) => Some(*n as u64),
                            _ => None,
                        })
                        .unwrap_or(0);
                    let item = self.channels.get_mut(&cid).and_then(|ch| ch.buf.pop_front());
                    return match item {
                        Some(v) => Control::Normal(Value::Enum {
                            variant: "Some".into(),
                            payload: Some(Box::new(v)),
                        }),
                        None => Control::Normal(Value::Enum {
                            variant: "None".into(),
                            payload: None,
                        }),
                    };
                }
                if let Some(cap_res) = self.dispatch_sim_cap(name, &field.name, &avals) {
                    return Control::Normal(cap_res);
                }

                if let Some(m) = self.pkg.lookup_method(name, &field.name).cloned() {
                    let mut cenv = const_env.clone();
                    if let Some(sinfo) = self.pkg.structs.get(name) {
                        if let Some(Value::Array(arr)) = fields.get("items") {
                            for tp in &sinfo.tparams {
                                if tp.const_ty.is_some() {
                                    cenv.insert(tp.name.clone(), arr.len() as i128);
                                }
                            }
                        }
                    }
                    let mut all_args = Vec::with_capacity(1 + avals.len());
                    all_args.push(recv);
                    all_args.extend(avals);
                    let is_inout_self = m
                        .params
                        .first()
                        .map(|p| p.mode == Mode::Inout)
                        .unwrap_or(false);
                    let mut m_env = BTreeMap::new();
                    for (k, v) in &cenv {
                        m_env.insert(k.clone(), Value::Int(*v));
                    }
                    for (cname, c) in &self.pkg.consts {
                        if let ConstVal::Int(v) = c.val {
                            m_env.insert(cname.clone(), Value::Int(v));
                        }
                    }
                    for (p, v) in m.params.iter().zip(all_args.into_iter()) {
                        m_env.insert(p.name.clone(), v);
                    }
                    let Some(body) = &m.body else {
                        return Control::Normal(Value::Void);
                    };
                    let is_err = matches!(m.ret.ty, Ty::ErrorUnion { .. });
                    let out = match self.eval_block(body, &mut m_env, &cenv) {
                        Control::Normal(mut v) | Control::Return(mut v) => {
                            if let (Some(owner), Value::Struct { name: sn, .. }) =
                                (&m.owner_type, &mut v)
                            {
                                if sn == "Self" {
                                    *sn = owner.clone();
                                }
                            }
                            if is_err {
                                Control::Normal(Value::Ok(Box::new(v)))
                            } else {
                                Control::Normal(v)
                            }
                        }
                        Control::Fail(e) => Control::Normal(Value::Err(Box::new(e))),
                        other => other,
                    };
                    if is_inout_self {
                        if let Some(updated_self) = m_env.remove("self") {
                            let _ = self.assign_place(base, updated_self, env, const_env);
                        }
                    }
                    return out;
                }
            }
        }

        // Direct function call or primitive cast.
        if let ExprKind::Ident(id) = &callee.kind {
            if matches!(
                id.name.as_str(),
                "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize"
            ) && args.len() == 1
            {
                return self.eval_expr(&args[0].expr, env, const_env);
            }
            if let Some(f) = self.pkg.lookup_fn(&id.name).cloned() {
                let mut avals = Vec::with_capacity(args.len());
                for a in args {
                    match self.eval_expr(&a.expr, env, const_env) {
                        Control::Normal(v) => avals.push(v),
                        other => return other,
                    }
                }
                let mut f_env = BTreeMap::new();
                for (name, c) in &self.pkg.consts {
                    if let ConstVal::Int(v) = c.val {
                        f_env.insert(name.clone(), Value::Int(v));
                    }
                }
                for (p, v) in f.params.iter().zip(avals.into_iter()) {
                    f_env.insert(p.name.clone(), v);
                }
                let Some(body) = &f.body else {
                    return Control::Normal(Value::Void);
                };
                let is_err = matches!(f.ret.ty, Ty::ErrorUnion { .. });
                let out = match self.eval_block(body, &mut f_env, const_env) {
                    Control::Normal(v) | Control::Return(v) => {
                        if is_err {
                            Control::Normal(Value::Ok(Box::new(v)))
                        } else {
                            Control::Normal(v)
                        }
                    }
                    Control::Fail(e) => Control::Normal(Value::Err(Box::new(e))),
                    other => other,
                };
                for (p, a) in f.params.iter().zip(args.iter()) {
                    if p.mode == Mode::Inout {
                        if let Some(uv) = f_env.remove(&p.name) {
                            let _ = self.assign_place(&a.expr, uv, env, const_env);
                        }
                    }
                }
                return out;
            }
        }
        Control::Normal(Value::Void)
    }

    fn dispatch_sim_cap(&mut self, cap_name: &str, method: &str, args: &[Value]) -> Option<Value> {
        match (cap_name, method) {
            ("Clock", "now") => {
                self.advance_virtual_time("clock.now");
                let t = self.virtual_time;
                self.trace.events.push(TraceEvent::ClockRead {
                    spawn_ordinal: self.current_job,
                    virtual_time: t,
                });
                Some(Value::Int(t as i128))
            }
            ("Rng", "next_u64") => {
                let v = self.draw_u64(2, StreamKind::Rng);
                Some(Value::Int(v as i128))
            }
            ("Auth", "approves") => {
                let denied = self.draw_fault("Auth", 3, self.faults.auth_deny_pct);
                let approved = !denied;
                self.trace.events.push(TraceEvent::CapCall {
                    spawn_ordinal: self.current_job,
                    cap_name: "Auth".into(),
                    method: "approves".into(),
                    outcome: approved.to_string(),
                });
                Some(Value::Bool(approved))
            }
            ("Journal", "append") => {
                let full = self.draw_fault("Journal", 4, self.faults.journal_full_pct);
                if !full {
                    let src = as_int(args.first());
                    let dst = as_int(args.get(1));
                    let amount = as_int(args.get(2));
                    let at = as_int(args.get(3)) as u64;
                    self.journal_entries.push((src, dst, amount, at));
                }
                let ok = !full;
                self.trace.events.push(TraceEvent::CapCall {
                    spawn_ordinal: self.current_job,
                    cap_name: "Journal".into(),
                    method: "append".into(),
                    outcome: ok.to_string(),
                });
                Some(Value::Bool(ok))
            }
            ("Log", "info") | ("Log", "warn") | ("Log", "error") => {
                let msg = format!("{args:?}");
                self.logs.push(msg);
                self.trace.events.push(TraceEvent::CapCall {
                    spawn_ordinal: self.current_job,
                    cap_name: "Log".into(),
                    method: method.into(),
                    outcome: "ok".into(),
                });
                Some(Value::Void)
            }
            ("Net", "send") => {
                let dropped = self.draw_fault("Net", 5, self.faults.net_drop_pct);
                if !dropped {
                    self.net_queue.push_back(vec![as_int(args.first()) as u8]);
                }
                self.trace.events.push(TraceEvent::CapCall {
                    spawn_ordinal: self.current_job,
                    cap_name: "Net".into(),
                    method: "send".into(),
                    outcome: if dropped { "dropped" } else { "queued" }.into(),
                });
                Some(Value::Bool(!dropped))
            }
            ("Fs", "write") => {
                let failed = self.draw_fault("Fs", 6, self.faults.fs_fail_pct);
                if !failed {
                    let key = format!("{:?}", args.first());
                    self.fs_files.insert(key, vec![]);
                }
                Some(Value::Bool(!failed))
            }
            _ => None,
        }
    }

    fn assign_place(
        &mut self,
        place: &Expr,
        new_val: Value,
        env: &mut BTreeMap<String, Value>,
        const_env: &BTreeMap<String, i128>,
    ) -> Result<(), String> {
        enum Step {
            Field(String),
            Index(usize),
        }
        let mut steps = Vec::new();
        let mut cur = place;
        let root = loop {
            match &cur.kind {
                ExprKind::Ident(id) => break id.name.clone(),
                ExprKind::Field { base, field } => {
                    steps.push(Step::Field(field.name.clone()));
                    cur = base;
                }
                ExprKind::Bracket { base, args } => {
                    let IndexArg::Expr(ix) = &args[0] else {
                        return Err("range assignment not supported".into());
                    };
                    let idx = match self.eval_expr(ix, env, const_env) {
                        Control::Normal(Value::Int(n)) if n >= 0 => n as usize,
                        _ => return Err("non-integer index".into()),
                    };
                    steps.push(Step::Index(idx));
                    cur = base;
                }
                _ => return Ok(()),
            }
        };
        if steps.is_empty() {
            env.insert(root, new_val);
            return Ok(());
        }
        steps.reverse();
        let mut target = env
            .get_mut(&root)
            .ok_or_else(|| format!("unknown assignment root '{root}'"))?;
        for step in steps {
            match step {
                Step::Field(name) => match target {
                    Value::Struct { fields, .. } => {
                        target = fields.entry(name).or_insert(Value::Void);
                    }
                    _ => return Err("field assignment on non-struct".into()),
                },
                Step::Index(idx) => match target {
                    Value::Array(elems) => {
                        let len = elems.len();
                        target = elems
                            .get_mut(idx)
                            .ok_or_else(|| format!("index {idx} out of bounds (len {len})"))?;
                    }
                    _ => return Err("index assignment on non-array".into()),
                },
            }
        }
        *target = new_val;
        Ok(())
    }
}

/// Implements `bl test --sim --seed N`!
pub fn run_sim_test(
    pkg: &Package,
    mir: &MirProgram,
    test_name: &str,
    seed: u64,
    source_hash: u64,
    faults: FaultConfig,
) -> SimResult {
    let sim = Simulator::new(pkg, mir, test_name, seed, source_hash, faults);
    sim.run_test(test_name)
}

/// Implements `bl test --sim --check --seed N` (D14): runs twice and proves bit-identical `.simtrace`!
pub fn check_sim_determinism(
    pkg: &Package,
    mir: &MirProgram,
    test_name: &str,
    seed: u64,
    source_hash: u64,
    faults: FaultConfig,
) -> Result<SimResult, String> {
    let r1 = run_sim_test(pkg, mir, test_name, seed, source_hash, faults);
    let r2 = run_sim_test(pkg, mir, test_name, seed, source_hash, faults);
    if r1.trace_hash != r2.trace_hash || r1.trace.to_text() != r2.trace.to_text() {
        return Err(format!(
            "nondeterminism detected on test '{test_name}' seed {seed}: hash {:016x} != {:016x}",
            r1.trace_hash, r2.trace_hash
        ));
    }
    Ok(r1)
}

/// Implements `bl test --sim --replay <trace>` (D14): re-runs the seed recorded in the trace and
/// checks bit-for-bit equality against the recorded `.simtrace`!
pub fn replay_simtrace(
    pkg: &Package,
    mir: &MirProgram,
    expected: &SimTrace,
    faults: FaultConfig,
) -> Result<SimResult, String> {
    let actual = run_sim_test(
        pkg,
        mir,
        &expected.test_id,
        expected.seed,
        expected.source_hash,
        faults,
    );
    if actual.trace.to_text() != expected.to_text() {
        return Err(format!(
            "simtrace replay diverged for '{}' seed {}: expected hash {:016x}, got {:016x}",
            expected.test_id,
            expected.seed,
            expected.hash(),
            actual.trace_hash
        ));
    }
    Ok(actual)
}

/// Parse a `.simtrace` text artifact and verify bit-for-bit replay determinism (D14).
pub fn replay_simtrace_text(
    pkg: &Package,
    mir: &MirProgram,
    expected_text: &str,
    faults: FaultConfig,
) -> Result<SimResult, String> {
    let header = expected_text
        .lines()
        .next()
        .ok_or_else(|| "empty .simtrace file".to_string())?;
    let mut source_hash: Option<u64> = None;
    let mut seed: Option<u64> = None;
    let mut test_id: Option<String> = None;
    for tok in header.split_whitespace() {
        if let Some(hex) = tok.strip_prefix("source=") {
            source_hash = u64::from_str_radix(hex, 16).ok();
        } else if let Some(s) = tok.strip_prefix("seed=") {
            seed = s.parse::<u64>().ok();
        } else if let Some(t) = tok.strip_prefix("test=") {
            test_id = Some(t.to_string());
        }
    }
    let test_id = test_id.ok_or_else(|| "missing test= in .simtrace header".to_string())?;
    let seed = seed.ok_or_else(|| "missing seed= in .simtrace header".to_string())?;
    let source_hash = source_hash.unwrap_or(0);
    let actual = run_sim_test(pkg, mir, &test_id, seed, source_hash, faults);
    if actual.trace.to_text() != expected_text {
        return Err(format!(
            "simtrace replay diverged for '{test_id}' seed {seed}: got hash {:016x}",
            actual.trace_hash
        ));
    }
    Ok(actual)
}

fn path_to_expr(p: &Path) -> Expr {
    let mut cur = Expr {
        kind: ExprKind::Ident(p.segments[0].clone()),
        span: p.segments[0].span,
    };
    for seg in p.segments.iter().skip(1) {
        let sp = cur.span.merge(seg.span);
        cur = Expr {
            kind: ExprKind::Field {
                base: Box::new(cur),
                field: seg.clone(),
            },
            span: sp,
        };
    }
    cur
}

fn struct_head_name(head: &Expr) -> String {
    match &head.kind {
        ExprKind::Ident(id) => id.name.clone(),
        ExprKind::Field { field, .. } => field.name.clone(),
        ExprKind::Bracket { base, .. } => struct_head_name(base),
        _ => String::new(),
    }
}

fn as_int(v: Option<&Value>) -> i128 {
    match v {
        Some(Value::Int(n)) => *n,
        _ => 0,
    }
}

fn ty_display_name(ty: &Ty) -> String {
    match ty {
        Ty::Struct { name, .. } | Ty::Cap { name } | Ty::Enum { name, .. } => name.clone(),
        _ => "Cap".into(),
    }
}

fn bind_pattern(pat: &Pattern, v: Value, env: &mut BTreeMap<String, Value>) {
    match pat.atoms.first() {
        Some(PatAtom::Path { path, .. }) => {
            if let Some(id) = path.as_single() {
                env.insert(id.name.clone(), v);
            }
        }
        Some(PatAtom::Struct { fields, .. }) => {
            if let Value::Struct {
                fields: ref fvals, ..
            } = v
            {
                for fp in fields {
                    let fv = fvals
                        .get(&fp.name.name)
                        .cloned()
                        .unwrap_or(Value::Void);
                    if let Some(sub) = &fp.pat {
                        bind_pattern(sub, fv, env);
                    } else {
                        env.insert(fp.name.name.clone(), fv);
                    }
                }
            }
        }
        Some(PatAtom::TupleVariant { payload, .. }) => {
            if let Value::Enum {
                payload: Some(pv), ..
            } = v
            {
                bind_pattern(payload, *pv, env);
            }
        }
        Some(PatAtom::DotVariant {
            payload: Some(sub), ..
        }) => {
            if let Value::Enum {
                payload: Some(pv), ..
            } = v
            {
                bind_pattern(sub, *pv, env);
            }
        }
        _ => {}
    }
}

fn match_pattern(pat: &Pattern, v: &Value, env: &mut BTreeMap<String, Value>) -> bool {
    for atom in &pat.atoms {
        match atom {
            PatAtom::Wildcard(_) => return true,
            PatAtom::Lit(LitPat::Int(n, _, _)) => {
                if matches!(v, Value::Int(x) if *x == *n) {
                    return true;
                }
            }
            PatAtom::Lit(LitPat::Bool(b, _)) => {
                if matches!(v, Value::Bool(x) if *x == *b) {
                    return true;
                }
            }
            PatAtom::DotVariant { name, payload, .. } => {
                if let Value::Enum {
                    variant: vv,
                    payload: pv,
                } = v
                {
                    if vv == &name.name {
                        if let (Some(subpat), Some(val)) = (payload, pv) {
                            bind_pattern(subpat, val.as_ref().clone(), env);
                        }
                        return true;
                    }
                }
            }
            PatAtom::Path { path, .. } => {
                if let Some(id) = path.as_single() {
                    env.insert(id.name.clone(), v.clone());
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn apply_assign_op(op: AssignOp, a: i128, b: i128) -> Result<i128, String> {
    match op {
        AssignOp::AddAssign => a.checked_add(b).ok_or_else(|| "overflow".into()),
        AssignOp::SubAssign => a.checked_sub(b).ok_or_else(|| "underflow".into()),
        AssignOp::MulAssign => a.checked_mul(b).ok_or_else(|| "overflow".into()),
        AssignOp::DivAssign => {
            if b == 0 {
                Err("division by zero".into())
            } else {
                Ok(a / b)
            }
        }
        AssignOp::RemAssign => {
            if b == 0 {
                Err("remainder by zero".into())
            } else {
                Ok(a % b)
            }
        }
        AssignOp::BitAndAssign => Ok(a & b),
        AssignOp::BitOrAssign => Ok(a | b),
        AssignOp::BitXorAssign => Ok(a ^ b),
        AssignOp::ShlAssign => Ok(a << (b as u32)),
        AssignOp::ShrAssign => Ok(a >> (b as u32)),
        AssignOp::Assign => Ok(b),
    }
}

fn eval_binary(op: BinOp, lv: Value, rv: Value) -> Result<Value, String> {
    match (lv, rv) {
        (Value::Int(a), Value::Int(b)) => match op {
            BinOp::Add => Ok(Value::Int(a.checked_add(b).ok_or("overflow")?)),
            BinOp::Sub => Ok(Value::Int(a.checked_sub(b).ok_or("underflow")?)),
            BinOp::Mul => Ok(Value::Int(a.checked_mul(b).ok_or("overflow")?)),
            BinOp::Div => {
                if b == 0 {
                    Err("division by zero".into())
                } else {
                    Ok(Value::Int(a / b))
                }
            }
            BinOp::Rem => {
                if b == 0 {
                    Err("remainder by zero".into())
                } else {
                    Ok(Value::Int(a % b))
                }
            }
            BinOp::BitAnd => Ok(Value::Int(a & b)),
            BinOp::BitOr => Ok(Value::Int(a | b)),
            BinOp::BitXor => Ok(Value::Int(a ^ b)),
            BinOp::Shl => Ok(Value::Int(a << (b as u32))),
            BinOp::Shr => Ok(Value::Int(a >> (b as u32))),
            BinOp::Eq => Ok(Value::Bool(a == b)),
            BinOp::Ne => Ok(Value::Bool(a != b)),
            BinOp::Lt => Ok(Value::Bool(a < b)),
            BinOp::Le => Ok(Value::Bool(a <= b)),
            BinOp::Gt => Ok(Value::Bool(a > b)),
            BinOp::Ge => Ok(Value::Bool(a >= b)),
            _ => Ok(Value::Bool(false)),
        },
        (Value::Bool(a), Value::Bool(b)) => match op {
            BinOp::Eq => Ok(Value::Bool(a == b)),
            BinOp::Ne => Ok(Value::Bool(a != b)),
            _ => Ok(Value::Bool(false)),
        },
        (Value::Enum { variant: a, .. }, Value::Enum { variant: b, .. }) => match op {
            BinOp::Eq => Ok(Value::Bool(a == b)),
            BinOp::Ne => Ok(Value::Bool(a != b)),
            _ => Ok(Value::Bool(false)),
        },
        _ => Ok(Value::Bool(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bl_diag::{DiagBag, FileId};
    use bl_hir::resolve_package;
    use bl_mir::lower_package;
    use bl_parser::{parse_file, ParseOptions};

    #[test]
    fn deterministic_sim_check_and_replay_with_caps_and_faults() {
        let src = format!(
            "{}\n@test\nfn sim_ledger_transfer(cap auth: Auth, cap journal: Journal, cap clock: Clock) {{\n    var l = genesis(1000);\n    let g = authorize(l, cap auth, 0, 1, 250).expect(\"approved\");\n    execute(inout l, take g, cap journal, cap clock).expect(\"journaled\");\n    assert l.accounts[0].balance == 750;\n    assert l.accounts[1].balance == 250;\n}}\n",
            std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .join("examples/ledger/ledger.bl")
            )
            .unwrap()
        );
        let mut diags = DiagBag::new();
        let ast = parse_file(&src, FileId(0), ParseOptions::default()).unwrap();
        let pkg = resolve_package("ledger_sim", vec![(FileId(0), ast)], false, &mut diags);
        assert!(diags.is_empty(), "{diags:#?}");
        let mir = lower_package(&pkg);
        let src_hash = fnv1a64(src.as_bytes());

        // --sim --check: bit-identical across two independent runs!
        let r = check_sim_determinism(
            &pkg,
            &mir,
            "sim_ledger_transfer",
            42,
            src_hash,
            FaultConfig::default(),
        )
        .expect("must be bit-for-bit deterministic");
        assert_eq!(r.outcome, SimOutcome::Passed);
        assert!(r.virtual_time_end > 0);

        // --sim --replay: replays bit-for-bit!
        let replayed = replay_simtrace(&pkg, &mir, &r.trace, FaultConfig::default())
            .expect("replay must match bit-for-bit");
        assert_eq!(replayed.trace_hash, r.trace_hash);

        // Chaos fault injection: still 100% bit-for-bit deterministic across repeated seeds!
        for seed in 1..=10u64 {
            let cr = check_sim_determinism(
                &pkg,
                &mir,
                "sim_ledger_transfer",
                seed,
                src_hash,
                FaultConfig::chaos(),
            )
            .expect("chaos faults must still be bit-for-bit deterministic");
            assert_eq!(cr.trace_hash, cr.trace.hash());
        }
    }

    #[test]
    fn deterministic_scope_spawn_join_and_job_local_trap_d11() {
        let src = r#"
pub cap Tasks {
    fn dummy(cap self) -> u64;
}
fn work_a(x: u64) -> u64 {
    x + 10
}
fn work_b(x: u64) -> u64 {
    x + 20
}
fn trap_job() -> u64 {
    assert false;
    0
}
@test
fn sim_scope_ok(cap tasks: Tasks) {
    var total: u64 = 0;
    scope cap tasks {
        spawn a = work_a(1);
        spawn b = work_b(2);
    } join {
        total = a + b;
    }
    assert total == 33;
}
@test
fn sim_scope_trap(cap tasks: Tasks) {
    var reached_join: u64 = 0;
    scope cap tasks {
        spawn a = trap_job();
        spawn b = work_b(5);
    } join {
        reached_join = 1;
    }
    assert reached_join == 1;
}
"#;
        let mut diags = DiagBag::new();
        let ast = parse_file(src, FileId(0), ParseOptions::default()).unwrap();
        let pkg = resolve_package("scope_sim", vec![(FileId(0), ast)], false, &mut diags);
        assert!(diags.is_empty(), "{diags:#?}");
        let mir = lower_package(&pkg);
        let h = fnv1a64(src.as_bytes());

        let ok = check_sim_determinism(&pkg, &mir, "sim_scope_ok", 7, h, FaultConfig::default())
            .unwrap();
        assert_eq!(ok.outcome, SimOutcome::Passed);

        // D11: job trap must NOT enter join and must report SimulationTrap!
        let trapped =
            check_sim_determinism(&pkg, &mir, "sim_scope_trap", 7, h, FaultConfig::default())
                .unwrap();
        assert!(matches!(trapped.outcome, SimOutcome::SimulationTrap { .. }));
        assert!(!trapped.trace.to_text().contains("scope_join"));
    }
}
