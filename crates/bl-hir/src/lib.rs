use bl_ast::*;
use bl_diag::{DiagBag, Diagnostic, FileId, SourceMap, Span};
use bl_parser::{parse_file, ParseOptions};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_COMPTIME_STEPS: u64 = 10_000_000;
pub const DEFAULT_COMPTIME_MEM_BYTES: usize = 64 * 1024 * 1024;
pub const VALUE_STACK_MAX_BYTES: usize = 64 * 1024;

/// Canonical resolved BiggerLang type (§4.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    Bool,
    U8,
    U16,
    U32,
    U64,
    Usize,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    /// Ghost-only mathematical integer (`int`).
    Int,
    Str,
    Void,
    Never,
    Option(Box<Ty>),
    ErrorUnion {
        ok: Box<Ty>,
        err: Box<Ty>,
    },
    Array {
        elem: Box<Ty>,
        len: ConstVal,
    },
    Slice(Box<Ty>),
    Refinement {
        name: String,
        base: Box<Ty>,
        targs: Vec<TyArg>,
    },
    Struct {
        name: String,
        targs: Vec<TyArg>,
        kind: StructKind,
    },
    Enum {
        name: String,
        targs: Vec<TyArg>,
    },
    Cap {
        name: String,
    },
    TypeParam(String),
    IntLit,
    FloatLit,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TyArg {
    Type(Ty),
    Const(ConstVal),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConstVal {
    Int(i128),
    Bool(bool),
    Param(String),
    Expr(String),
}

impl ConstVal {
    pub fn as_i128(&self) -> Option<i128> {
        match self {
            ConstVal::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn display(&self) -> String {
        match self {
            ConstVal::Int(v) => v.to_string(),
            ConstVal::Bool(b) => b.to_string(),
            ConstVal::Param(p) => p.clone(),
            ConstVal::Expr(e) => e.clone(),
        }
    }
}

impl Ty {
    pub fn is_int(&self) -> bool {
        matches!(
            self,
            Ty::U8
                | Ty::U16
                | Ty::U32
                | Ty::U64
                | Ty::Usize
                | Ty::I8
                | Ty::I16
                | Ty::I32
                | Ty::I64
                | Ty::Int
                | Ty::IntLit
        )
    }

    pub fn is_machine_int(&self) -> bool {
        matches!(
            self,
            Ty::U8
                | Ty::U16
                | Ty::U32
                | Ty::U64
                | Ty::Usize
                | Ty::I8
                | Ty::I16
                | Ty::I32
                | Ty::I64
        )
    }

    pub fn is_unsigned(&self) -> bool {
        matches!(self, Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::Usize)
    }

    pub fn is_signed(&self) -> bool {
        matches!(self, Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::Int)
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Ty::F32 | Ty::F64 | Ty::FloatLit)
    }

    pub fn is_linear(&self) -> bool {
        matches!(
            self,
            Ty::Struct {
                kind: StructKind::Linear,
                ..
            }
        )
    }

    pub fn is_view(&self) -> bool {
        matches!(
            self,
            Ty::Struct {
                kind: StructKind::View,
                ..
            } | Ty::Slice(_)
                | Ty::Str
        )
    }

    pub fn is_cap(&self) -> bool {
        matches!(self, Ty::Cap { .. })
    }

    pub fn int_bounds(&self) -> Option<(i128, i128)> {
        Some(match self {
            Ty::U8 => (0, u8::MAX as i128),
            Ty::U16 => (0, u16::MAX as i128),
            Ty::U32 => (0, u32::MAX as i128),
            Ty::U64 | Ty::Usize => (0, u64::MAX as i128),
            Ty::I8 => (i8::MIN as i128, i8::MAX as i128),
            Ty::I16 => (i16::MIN as i128, i16::MAX as i128),
            Ty::I32 => (i32::MIN as i128, i32::MAX as i128),
            Ty::I64 => (i64::MIN as i128, i64::MAX as i128),
            Ty::Refinement { base, .. } => return base.int_bounds(),
            _ => return None,
        })
    }

    pub fn bit_width(&self) -> Option<u32> {
        Some(match self {
            Ty::U8 | Ty::I8 => 8,
            Ty::U16 | Ty::I16 => 16,
            Ty::U32 | Ty::I32 | Ty::F32 => 32,
            Ty::U64 | Ty::I64 | Ty::Usize | Ty::F64 => 64,
            Ty::Refinement { base, .. } => return base.bit_width(),
            _ => return None,
        })
    }

    /// Strip nominal refinement wrapper for read/operand position (§4.4).
    pub fn unrefine(&self) -> &Ty {
        match self {
            Ty::Refinement { base, .. } => base.unrefine(),
            other => other,
        }
    }

    pub fn display(&self) -> String {
        match self {
            Ty::Bool => "bool".into(),
            Ty::U8 => "u8".into(),
            Ty::U16 => "u16".into(),
            Ty::U32 => "u32".into(),
            Ty::U64 => "u64".into(),
            Ty::Usize => "usize".into(),
            Ty::I8 => "i8".into(),
            Ty::I16 => "i16".into(),
            Ty::I32 => "i32".into(),
            Ty::I64 => "i64".into(),
            Ty::F32 => "f32".into(),
            Ty::F64 => "f64".into(),
            Ty::Int => "int".into(),
            Ty::Str => "str".into(),
            Ty::Void => "void".into(),
            Ty::Never => "!".into(),
            Ty::Option(inner) => format!("?{}", inner.display()),
            Ty::ErrorUnion { ok, err } => format!("{} ! {}", ok.display(), err.display()),
            Ty::Array { elem, len } => format!("[{}; {}]", elem.display(), len.display()),
            Ty::Slice(elem) => format!("[{}]", elem.display()),
            Ty::Refinement { name, targs, .. }
            | Ty::Struct { name, targs, .. }
            | Ty::Enum { name, targs } => {
                if targs.is_empty() {
                    name.clone()
                } else {
                    let parts: Vec<String> = targs
                        .iter()
                        .map(|a| match a {
                            TyArg::Type(t) => t.display(),
                            TyArg::Const(c) => c.display(),
                        })
                        .collect();
                    format!("{name}[{}]", parts.join(", "))
                }
            }
            Ty::Cap { name } => name.clone(),
            Ty::TypeParam(n) => n.clone(),
            Ty::IntLit => "{int}".into(),
            Ty::FloatLit => "{float}".into(),
            Ty::Unknown => "_".into(),
        }
    }

    /// Substitute type & const parameters in a type.
    pub fn subst(&self, ty_map: &BTreeMap<String, Ty>, const_map: &BTreeMap<String, ConstVal>) -> Ty {
        match self {
            Ty::TypeParam(n) => ty_map.get(n).cloned().unwrap_or_else(|| self.clone()),
            Ty::Option(inner) => Ty::Option(Box::new(inner.subst(ty_map, const_map))),
            Ty::ErrorUnion { ok, err } => Ty::ErrorUnion {
                ok: Box::new(ok.subst(ty_map, const_map)),
                err: Box::new(err.subst(ty_map, const_map)),
            },
            Ty::Array { elem, len } => Ty::Array {
                elem: Box::new(elem.subst(ty_map, const_map)),
                len: subst_const(len, const_map),
            },
            Ty::Slice(elem) => Ty::Slice(Box::new(elem.subst(ty_map, const_map))),
            Ty::Refinement { name, base, targs } => Ty::Refinement {
                name: name.clone(),
                base: Box::new(base.subst(ty_map, const_map)),
                targs: targs
                    .iter()
                    .map(|a| subst_ty_arg(a, ty_map, const_map))
                    .collect(),
            },
            Ty::Struct { name, targs, kind } => Ty::Struct {
                name: name.clone(),
                targs: targs
                    .iter()
                    .map(|a| subst_ty_arg(a, ty_map, const_map))
                    .collect(),
                kind: *kind,
            },
            Ty::Enum { name, targs } => Ty::Enum {
                name: name.clone(),
                targs: targs
                    .iter()
                    .map(|a| subst_ty_arg(a, ty_map, const_map))
                    .collect(),
            },
            _ => self.clone(),
        }
    }
}

fn subst_const(c: &ConstVal, const_map: &BTreeMap<String, ConstVal>) -> ConstVal {
    match c {
        ConstVal::Param(p) => const_map.get(p).cloned().unwrap_or_else(|| c.clone()),
        ConstVal::Expr(e) => {
            if let Some(v) = const_map.get(e) {
                return v.clone();
            }
            // Handle simple `usize(N)` wrapper.
            if let Some(inner) = e.strip_prefix("usize(").and_then(|s| s.strip_suffix(')')) {
                if let Some(v) = const_map.get(inner) {
                    return v.clone();
                }
            }
            c.clone()
        }
        _ => c.clone(),
    }
}

fn subst_ty_arg(
    a: &TyArg,
    ty_map: &BTreeMap<String, Ty>,
    const_map: &BTreeMap<String, ConstVal>,
) -> TyArg {
    match a {
        TyArg::Type(t) => TyArg::Type(t.subst(ty_map, const_map)),
        TyArg::Const(c) => TyArg::Const(subst_const(c, const_map)),
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedTParam {
    pub name: String,
    pub is_const: bool,
    pub is_ghost_index: bool,
    pub const_ty: Option<Ty>,
    pub bounds: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ConstInfo {
    pub is_pub: bool,
    pub name: String,
    pub ty: Ty,
    pub val: ConstVal,
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TypeInfo {
    pub is_pub: bool,
    pub name: String,
    pub tparams: Vec<ResolvedTParam>,
    pub base_ty: Ty,
    pub refinement: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ResolvedField {
    pub is_pub: bool,
    pub is_ghost: bool,
    pub name: String,
    pub ty: Ty,
    pub ty_ast: Option<TypeExpr>,
    pub where_clause: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct StructInfo {
    pub is_pub: bool,
    pub kind: StructKind,
    pub name: String,
    pub tparams: Vec<ResolvedTParam>,
    pub fields: Vec<ResolvedField>,
    pub invariants: Vec<Expr>,
    pub derives: Vec<String>,
    pub is_affine: bool,
    pub is_trusted: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedVariant {
    pub name: String,
    pub payload: Option<Ty>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumInfo {
    pub is_pub: bool,
    pub name: String,
    pub tparams: Vec<ResolvedTParam>,
    pub variants: Vec<ResolvedVariant>,
    pub derives: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TraitInfo {
    pub is_pub: bool,
    pub name: String,
    pub decl: TraitDecl,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct CapFieldInfo {
    pub name: String,
    pub cap_ty: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct CapInfo {
    pub is_pub: bool,
    pub name: String,
    pub fields: Vec<CapFieldInfo>,
    pub methods: Vec<FnInfo>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ResolvedParam {
    pub mode: Mode,
    pub name: String,
    pub ty: Ty,
    pub ty_ast: Option<TypeExpr>,
    pub where_clause: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ResolvedRet {
    pub mode: RetMode,
    pub binder: Option<String>,
    pub ty: Ty,
    pub ty_ast: Option<TypeExpr>,
    pub origin: Option<String>,
    pub where_clause: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FnInfo {
    pub key: String,
    pub owner_type: Option<String>,
    pub owner_tparams: Vec<ResolvedTParam>,
    pub is_pub: bool,
    pub is_trait_impl: bool,
    pub is_test: bool,
    pub is_bits: bool,
    pub is_trusted: bool,
    pub fuel: Option<u64>,
    pub kind: FnKind,
    pub name: String,
    pub tparams: Vec<ResolvedTParam>,
    pub params: Vec<ResolvedParam>,
    pub ret: ResolvedRet,
    pub clauses: Vec<Clause>,
    pub default_failure_frames: Vec<String>,
    pub body: Option<Block>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LemmaInfo {
    pub key: String,
    pub owner_type: Option<String>,
    pub is_pub: bool,
    pub name: String,
    pub tparams: Vec<ResolvedTParam>,
    pub params: Vec<ResolvedParam>,
    pub clauses: Vec<Clause>,
    pub body: Option<Block>,
    pub span: Span,
}

/// Resolved package / compilation unit ready for Tier-0 checking, MIR, verification, and codegen.
#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub is_std: bool,
    pub uses: Vec<String>,
    pub consts: BTreeMap<String, ConstInfo>,
    pub types: BTreeMap<String, TypeInfo>,
    pub structs: BTreeMap<String, StructInfo>,
    pub enums: BTreeMap<String, EnumInfo>,
    pub traits: BTreeMap<String, TraitInfo>,
    pub impl_pairs: BTreeSet<(String, String)>,
    pub caps: BTreeMap<String, CapInfo>,
    pub funcs: Vec<FnInfo>,
    pub fn_index: BTreeMap<String, usize>,
    pub lemmas: Vec<LemmaInfo>,
    pub comptime_asserts: Vec<ComptimeAssertDecl>,
    pub files: Vec<(FileId, File)>,
}

impl Package {
    pub fn new(name: impl Into<String>, is_std: bool) -> Self {
        Self {
            name: name.into(),
            is_std,
            uses: Vec::new(),
            consts: BTreeMap::new(),
            types: BTreeMap::new(),
            structs: BTreeMap::new(),
            enums: BTreeMap::new(),
            traits: BTreeMap::new(),
            impl_pairs: BTreeSet::new(),
            caps: BTreeMap::new(),
            funcs: Vec::new(),
            fn_index: BTreeMap::new(),
            lemmas: Vec::new(),
            comptime_asserts: Vec::new(),
            files: Vec::new(),
        }
    }

    /// Compute natural-alignment size and alignment in bytes (§5.2: declaration order, never reordered).
    pub fn layout_of(&self, ty: &Ty) -> Option<(usize, usize)> {
        match ty {
            Ty::Void | Ty::Never | Ty::Int | Ty::Cap { .. } => Some((0, 1)),
            Ty::Bool | Ty::U8 | Ty::I8 => Some((1, 1)),
            Ty::U16 | Ty::I16 => Some((2, 2)),
            Ty::U32 | Ty::I32 | Ty::F32 => Some((4, 4)),
            Ty::U64 | Ty::I64 | Ty::Usize | Ty::F64 => Some((8, 8)),
            Ty::Str | Ty::Slice(_) => Some((16, 8)), // (ptr, len)
            Ty::Refinement { base, .. } => self.layout_of(base),
            Ty::Option(inner) => {
                let (sz, al) = self.layout_of(inner)?;
                let align = al.max(1);
                let size = align_up(1 + sz, align);
                Some((size, align))
            }
            Ty::ErrorUnion { ok, err } => {
                let (sz_ok, al_ok) = self.layout_of(ok)?;
                let (sz_err, al_err) = self.layout_of(err)?;
                let align = al_ok.max(al_err).max(1);
                let payload = sz_ok.max(sz_err);
                Some((align_up(1 + align_up(payload, align), align), align))
            }
            Ty::Array { elem, len } => {
                let n = len.as_i128()?;
                if n < 0 {
                    return None;
                }
                let (sz, al) = self.layout_of(elem)?;
                Some((sz.checked_mul(n as usize)?, al))
            }
            Ty::Struct { name, targs, .. } => {
                let s = self.structs.get(name)?;
                let (ty_map, const_map) = build_subst_maps(&s.tparams, targs);
                let mut offset = 0usize;
                let mut max_align = 1usize;
                for f in &s.fields {
                    if f.is_ghost {
                        continue; // G006: ghost fields never affect layout
                    }
                    let fty = f.ty.subst(&ty_map, &const_map);
                    let (sz, al) = self.layout_of(&fty)?;
                    max_align = max_align.max(al);
                    offset = align_up(offset, al).checked_add(sz)?;
                }
                Some((align_up(offset, max_align), max_align))
            }
            Ty::Enum { name, targs } => {
                let e = self.enums.get(name)?;
                let (ty_map, const_map) = build_subst_maps(&e.tparams, targs);
                let mut max_payload = 0usize;
                let mut max_align = 1usize;
                for v in &e.variants {
                    if let Some(p) = &v.payload {
                        let pty = p.subst(&ty_map, &const_map);
                        let (sz, al) = self.layout_of(&pty)?;
                        max_payload = max_payload.max(sz);
                        max_align = max_align.max(al);
                    }
                }
                let total = if max_payload == 0 {
                    1
                } else {
                    align_up(align_up(1, max_align) + max_payload, max_align)
                };
                Some((total, max_align))
            }
            Ty::TypeParam(_) | Ty::IntLit | Ty::FloatLit | Ty::Unknown => None,
        }
    }

    pub fn lookup_fn(&self, key: &str) -> Option<&FnInfo> {
        self.fn_index.get(key).map(|&i| &self.funcs[i])
    }

    pub fn lookup_method(&self, ty_name: &str, method: &str) -> Option<&FnInfo> {
        let key = format!("{ty_name}.{method}");
        self.lookup_fn(&key)
    }

    /// Serialize compact `<pkg>.blmeta` package interface summary (§8.1).
    pub fn to_blmeta(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("# blmeta v1 package={}\n", self.name));
        for u in &self.uses {
            out.push_str(&format!("use {u}\n"));
        }
        for (name, c) in &self.consts {
            if c.is_pub {
                out.push_str(&format!(
                    "pub const {name}: {} = {}\n",
                    c.ty.display(),
                    c.val.display()
                ));
            }
        }
        for (name, t) in &self.types {
            if t.is_pub {
                out.push_str(&format!(
                    "pub type {name} = {}{}\n",
                    t.base_ty.display(),
                    if t.refinement.is_some() { " where <pred>" } else { "" }
                ));
            }
        }
        for (name, s) in &self.structs {
            if s.is_pub {
                let layout = self
                    .layout_of(&Ty::Struct {
                        name: name.clone(),
                        targs: Vec::new(),
                        kind: s.kind,
                    })
                    .map(|(sz, al)| format!(" size={sz} align={al}"))
                    .unwrap_or_else(|| " generic".into());
                out.push_str(&format!(
                    "pub struct {name} kind={:?} invariants={}{layout}\n",
                    s.kind,
                    s.invariants.len()
                ));
            }
        }
        for (name, e) in &self.enums {
            if e.is_pub {
                let vnames: Vec<&str> = e.variants.iter().map(|v| v.name.as_str()).collect();
                out.push_str(&format!("pub enum {name} {{{}}}\n", vnames.join(", ")));
            }
        }
        for f in &self.funcs {
            if f.is_pub {
                let ps: Vec<String> = f
                    .params
                    .iter()
                    .map(|p| format!("{} {}: {}", p.mode.as_str(), p.name, p.ty.display()))
                    .collect();
                out.push_str(&format!(
                    "pub fn {}({}) -> {} clauses={}\n",
                    f.key,
                    ps.join(", "),
                    f.ret.ty.display(),
                    f.clauses.len()
                ));
            }
        }
        out
    }
}

pub fn align_up(val: usize, align: usize) -> usize {
    if align <= 1 {
        val
    } else {
        (val + align - 1) & !(align - 1)
    }
}

pub fn build_subst_maps(
    tparams: &[ResolvedTParam],
    targs: &[TyArg],
) -> (BTreeMap<String, Ty>, BTreeMap<String, ConstVal>) {
    let mut ty_map = BTreeMap::new();
    let mut const_map = BTreeMap::new();
    for (tp, arg) in tparams.iter().zip(targs.iter()) {
        if tp.is_const || tp.is_ghost_index {
            if let TyArg::Const(c) = arg {
                const_map.insert(tp.name.clone(), c.clone());
            }
        } else if let TyArg::Type(t) = arg {
            ty_map.insert(tp.name.clone(), t.clone());
        }
    }
    (ty_map, const_map)
}

/// Resolve one or more parsed files into a single BiggerLang `Package`.
pub fn resolve_package(
    pkg_name: &str,
    files: Vec<(FileId, File)>,
    is_std: bool,
    diags: &mut DiagBag,
) -> Package {
    let mut pkg = Package::new(pkg_name, is_std);

    // Pass 1: register top-level names (types, structs, enums, traits, caps, consts).
    for &(_, ref file) in &files {
        for item in &file.items {
            match &item.decl {
                Decl::Use(u) => pkg.uses.push(u.path.dotted()),
                Decl::Struct(s) => {
                    let derives = extract_derives(&item.attrs);
                    let is_affine = item.attrs.iter().any(|a| a.kind == AttrKind::Affine);
                    let is_trusted = item.attrs.iter().any(|a| a.kind == AttrKind::Trusted);
                    pkg.structs.insert(
                        s.name.name.clone(),
                        StructInfo {
                            is_pub: item.is_pub,
                            kind: s.kind,
                            name: s.name.name.clone(),
                            tparams: Vec::new(),
                            fields: Vec::new(),
                            invariants: s.invariants.clone(),
                            derives,
                            is_affine,
                            is_trusted,
                            span: s.span,
                        },
                    );
                }
                Decl::Enum(e) => {
                    let derives = extract_derives(&item.attrs);
                    pkg.enums.insert(
                        e.name.name.clone(),
                        EnumInfo {
                            is_pub: item.is_pub,
                            name: e.name.name.clone(),
                            tparams: Vec::new(),
                            variants: Vec::new(),
                            derives,
                            span: e.span,
                        },
                    );
                }
                Decl::Type(t) => {
                    pkg.types.insert(
                        t.name.name.clone(),
                        TypeInfo {
                            is_pub: item.is_pub,
                            name: t.name.name.clone(),
                            tparams: Vec::new(),
                            base_ty: Ty::Unknown,
                            refinement: t.refinement.clone(),
                            span: t.span,
                        },
                    );
                }
                Decl::Trait(tr) => {
                    pkg.traits.insert(
                        tr.name.name.clone(),
                        TraitInfo {
                            is_pub: item.is_pub,
                            name: tr.name.name.clone(),
                            decl: tr.clone(),
                            span: tr.span,
                        },
                    );
                }
                Decl::Cap(c) => {
                    pkg.caps.insert(
                        c.name.name.clone(),
                        CapInfo {
                            is_pub: item.is_pub,
                            name: c.name.name.clone(),
                            fields: Vec::new(),
                            methods: Vec::new(),
                            span: c.span,
                        },
                    );
                }
                Decl::Const(c) => {
                    pkg.consts.insert(
                        c.name.name.clone(),
                        ConstInfo {
                            is_pub: item.is_pub,
                            name: c.name.name.clone(),
                            ty: Ty::Unknown,
                            val: ConstVal::Expr(c.name.name.clone()),
                            expr: c.value.clone(),
                            span: c.span,
                        },
                    );
                }
                Decl::ComptimeAssert(ca) => pkg.comptime_asserts.push(ca.clone()),
                _ => {}
            }
        }
    }

    // Pass 2: resolve type aliases & nominal refinements, constants (with hermetic comptime eval).
    let mut raw_types = Vec::new();
    let mut raw_consts = Vec::new();
    for &(_, ref file) in &files {
        for item in &file.items {
            match &item.decl {
                Decl::Type(t) => raw_types.push(t.clone()),
                Decl::Const(c) => raw_consts.push(c.clone()),
                _ => {}
            }
        }
    }

    for t in &raw_types {
        let tparams = resolve_tparams(&pkg, &t.tparams, diags);
        let tparam_names: BTreeSet<String> = tparams.iter().map(|p| p.name.clone()).collect();
        let base_ty = resolve_type_expr(&pkg, &t.ty, None, &tparam_names, diags);
        if let Some(info) = pkg.types.get_mut(&t.name.name) {
            info.tparams = tparams;
            info.base_ty = base_ty;
        }
    }

    // Evaluate constants in topological / multi-pass order.
    for _pass in 0..4 {
        for c in &raw_consts {
            let ty = resolve_type_expr(&pkg, &c.ty, None, &BTreeSet::new(), diags);
            let mut eval = ComptimeEval::new(&pkg);
            let val = match eval.eval_expr(&c.value) {
                Ok(v) => v,
                Err(_) => ConstVal::Expr(c.name.name.clone()),
            };
            if let Some(info) = pkg.consts.get_mut(&c.name.name) {
                info.ty = ty;
                info.val = val;
            }
        }
    }
    // Check constant evaluation errors once after convergence.
    for c in &raw_consts {
        let mut eval = ComptimeEval::new(&pkg);
        if let Err(d) = eval.eval_expr(&c.value) {
            diags.push(d);
        }
    }

    // Pass 3: resolve struct fields, enum variants (including `..Spread` and R032 duplicate check), caps.
    let mut raw_structs = Vec::new();
    let mut raw_enums = Vec::new();
    let mut raw_caps = Vec::new();
    for &(_, ref file) in &files {
        for item in &file.items {
            match &item.decl {
                Decl::Struct(s) => raw_structs.push(s.clone()),
                Decl::Enum(e) => raw_enums.push(e.clone()),
                Decl::Cap(c) => raw_caps.push(c.clone()),
                _ => {}
            }
        }
    }

    for s in &raw_structs {
        let tparams = resolve_tparams(&pkg, &s.tparams, diags);
        let tparam_names: BTreeSet<String> = tparams.iter().map(|p| p.name.clone()).collect();
        let mut fields = Vec::new();
        for f in &s.fields {
            let ty = resolve_type_expr(&pkg, &f.ty, None, &tparam_names, diags);
            fields.push(ResolvedField {
                is_pub: f.is_pub,
                is_ghost: f.is_ghost,
                name: f.name.name.clone(),
                ty,
                ty_ast: Some(f.ty.clone()),
                where_clause: f.where_clause.clone(),
                span: f.span,
            });
        }
        if let Some(info) = pkg.structs.get_mut(&s.name.name) {
            info.tparams = tparams;
            info.fields = fields;
        }
    }

    // Resolve enums without spreads first, then expand spreads (R75 / R032).
    for e in &raw_enums {
        let tparams = resolve_tparams(&pkg, &e.tparams, diags);
        let tparam_names: BTreeSet<String> = tparams.iter().map(|p| p.name.clone()).collect();
        let mut variants = Vec::new();
        for v in &e.variants {
            if let VariantDecl::Variant {
                name,
                payload,
                span,
            } = v
            {
                let pty = payload
                    .as_ref()
                    .map(|p| resolve_type_expr(&pkg, p, None, &tparam_names, diags));
                variants.push(ResolvedVariant {
                    name: name.name.clone(),
                    payload: pty,
                    span: *span,
                });
            }
        }
        if let Some(info) = pkg.enums.get_mut(&e.name.name) {
            info.tparams = tparams;
            info.variants = variants;
        }
    }
    for e in &raw_enums {
        let tparam_names: BTreeSet<String> = pkg
            .enums
            .get(&e.name.name)
            .map(|i| i.tparams.iter().map(|p| p.name.clone()).collect())
            .unwrap_or_default();
        let mut expanded = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for v in &e.variants {
            match v {
                VariantDecl::Spread { path, span } => {
                    let target_name = path.dotted();
                    if let Some(src_enum) = pkg.enums.get(&target_name).cloned() {
                        for sv in src_enum.variants {
                            if !seen.insert(sv.name.clone()) {
                                diags.push(Diagnostic::new(
                                    "R032",
                                    *span,
                                    format!(
                                        "duplicate enum variant '{}' introduced by spread '..{}'",
                                        sv.name, target_name
                                    ),
                                ));
                            } else {
                                expanded.push(sv);
                            }
                        }
                    } else {
                        diags.push(Diagnostic::new(
                            "R001",
                            *span,
                            format!("unresolved enum '{}' in spread", target_name),
                        ));
                    }
                }
                VariantDecl::Variant {
                    name,
                    payload,
                    span,
                } => {
                    if !seen.insert(name.name.clone()) {
                        diags.push(Diagnostic::new(
                            "R032",
                            *span,
                            format!("duplicate enum variant '{}'", name.name),
                        ));
                    } else {
                        let pty = payload
                            .as_ref()
                            .map(|p| resolve_type_expr(&pkg, p, None, &tparam_names, diags));
                        expanded.push(ResolvedVariant {
                            name: name.name.clone(),
                            payload: pty,
                            span: *span,
                        });
                    }
                }
            }
        }
        if let Some(info) = pkg.enums.get_mut(&e.name.name) {
            info.variants = expanded;
        }
    }

    for c in &raw_caps {
        let mut cfields = Vec::new();
        for f in &c.fields {
            cfields.push(CapFieldInfo {
                name: f.name.name.clone(),
                cap_ty: f.path.dotted(),
                span: f.span,
            });
        }
        let self_ty = Ty::Cap {
            name: c.name.name.clone(),
        };
        let mut methods = Vec::new();
        for m in &c.methods {
            let fi = resolve_fn(
                &pkg,
                m,
                &[],
                true,
                Some(c.name.name.clone()),
                &[],
                Some(&self_ty),
                false,
                diags,
            );
            methods.push(fi);
        }
        if let Some(info) = pkg.caps.get_mut(&c.name.name) {
            info.fields = cfields;
            info.methods = methods;
        }
    }

    // Pass 4: resolve functions, impls (with coherence check), and lemmas.
    for &(_, ref file) in &files {
        for item in &file.items {
            match &item.decl {
                Decl::Fn(f) => {
                    let fi = resolve_fn(
                        &pkg,
                        f,
                        &item.attrs,
                        item.is_pub,
                        None,
                        &[],
                        None,
                        false,
                        diags,
                    );
                    let idx = pkg.funcs.len();
                    pkg.fn_index.insert(fi.key.clone(), idx);
                    pkg.funcs.push(fi);
                }
                Decl::Lemma(l) => {
                    let li = resolve_lemma(&pkg, l, item.is_pub, None, &[], None, diags);
                    pkg.lemmas.push(li);
                }
                Decl::Impl(im) => {
                    let owner_tparams = resolve_tparams(&pkg, &im.tparams, diags);
                    let tparam_names: BTreeSet<String> =
                        owner_tparams.iter().map(|p| p.name.clone()).collect();
                    let (is_trait_impl, owner_nom) = if let Some(target) = &im.target {
                        let trait_name = im.head.path.dotted();
                        let target_name = target.path.dotted();
                        if !pkg.impl_pairs.insert((trait_name.clone(), target_name.clone())) {
                            diags.push(Diagnostic::new(
                                "R033",
                                im.span,
                                format!(
                                    "overlapping impl of trait '{}' for '{}'",
                                    trait_name, target_name
                                ),
                            ));
                        }
                        (true, target)
                    } else {
                        (false, &im.head)
                    };
                    let owner_name = owner_nom.path.dotted();
                    let self_ty =
                        resolve_nom_type(&pkg, owner_nom, None, &tparam_names, diags);
                    for member in &im.items {
                        match &member.kind {
                            ImplItemKind::Fn(f) => {
                                let fi = resolve_fn(
                                    &pkg,
                                    f,
                                    &[],
                                    member.is_pub,
                                    Some(owner_name.clone()),
                                    &owner_tparams,
                                    Some(&self_ty),
                                    is_trait_impl,
                                    diags,
                                );
                                let idx = pkg.funcs.len();
                                pkg.fn_index.insert(fi.key.clone(), idx);
                                pkg.funcs.push(fi);
                            }
                            ImplItemKind::Lemma(l) => {
                                let li = resolve_lemma(
                                    &pkg,
                                    l,
                                    member.is_pub,
                                    Some(owner_name.clone()),
                                    &owner_tparams,
                                    Some(&self_ty),
                                    diags,
                                );
                                pkg.lemmas.push(li);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pkg.files = files;
    pkg
}

fn extract_derives(attrs: &[Attr]) -> Vec<String> {
    let mut out = Vec::new();
    for a in attrs {
        if a.kind == AttrKind::Derive {
            if let Some(args) = &a.args {
                for arg in args {
                    if let AttrArg::Ident(id) = arg {
                        out.push(id.name.clone());
                    }
                }
            }
        }
    }
    out
}

fn resolve_tparams(pkg: &Package, tparams: &[TParam], diags: &mut DiagBag) -> Vec<ResolvedTParam> {
    let mut out = Vec::new();
    for tp in tparams {
        match tp {
            TParam::Type { name, bounds, span } => out.push(ResolvedTParam {
                name: name.name.clone(),
                is_const: false,
                is_ghost_index: false,
                const_ty: None,
                bounds: bounds.iter().map(|b| b.dotted()).collect(),
                span: *span,
            }),
            TParam::Const { name, ty, span } => {
                let cty = resolve_type_expr(pkg, ty, None, &BTreeSet::new(), diags);
                out.push(ResolvedTParam {
                    name: name.name.clone(),
                    is_const: true,
                    is_ghost_index: false,
                    const_ty: Some(cty),
                    bounds: Vec::new(),
                    span: *span,
                });
            }
            TParam::Ghost { name, ty, span } => {
                let cty = resolve_type_expr(pkg, ty, None, &BTreeSet::new(), diags);
                out.push(ResolvedTParam {
                    name: name.name.clone(),
                    is_const: false,
                    is_ghost_index: true,
                    const_ty: Some(cty),
                    bounds: Vec::new(),
                    span: *span,
                });
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn resolve_fn(
    pkg: &Package,
    f: &FnDecl,
    attrs: &[Attr],
    is_pub: bool,
    owner_type: Option<String>,
    owner_tparams: &[ResolvedTParam],
    self_ty: Option<&Ty>,
    is_trait_impl: bool,
    diags: &mut DiagBag,
) -> FnInfo {
    let fn_tparams = resolve_tparams(pkg, &f.tparams, diags);
    let mut tparam_names: BTreeSet<String> = owner_tparams.iter().map(|p| p.name.clone()).collect();
    for p in &fn_tparams {
        tparam_names.insert(p.name.clone());
    }

    let mut params = Vec::new();
    for p in &f.params {
        let ty = if let Some(te) = &p.ty {
            resolve_type_expr(pkg, te, self_ty, &tparam_names, diags)
        } else if p.name.name == "self" {
            self_ty.cloned().unwrap_or(Ty::Unknown)
        } else {
            Ty::Unknown
        };
        params.push(ResolvedParam {
            mode: p.mode,
            name: p.name.name.clone(),
            ty,
            ty_ast: p.ty.clone(),
            where_clause: p.where_clause.clone(),
            span: p.span,
        });
    }

    let ret = if let Some(r) = &f.ret {
        ResolvedRet {
            mode: r.mode,
            binder: r.binder.as_ref().map(|b| b.name.clone()),
            ty: resolve_type_expr(pkg, &r.ty, self_ty, &tparam_names, diags),
            ty_ast: Some(r.ty.clone()),
            origin: r.origin.as_ref().map(|o| o.name.clone()),
            where_clause: r.where_clause.clone(),
            span: r.span,
        }
    } else {
        ResolvedRet {
            mode: RetMode::Value,
            binder: None,
            ty: Ty::Void,
            ty_ast: None,
            origin: None,
            where_clause: None,
            span: f.span,
        }
    };

    let key = match &owner_type {
        Some(ot) => format!("{ot}.{}", f.name.name),
        None => f.name.name.clone(),
    };
    let is_test = attrs.iter().any(|a| a.kind == AttrKind::Test);
    let is_bits = attrs.iter().any(|a| a.kind == AttrKind::Bits);
    let is_trusted = attrs.iter().any(|a| a.kind == AttrKind::Trusted);
    let fuel = attrs.iter().find_map(|a| {
        if a.kind == AttrKind::Fuel {
            a.args.as_ref().and_then(|v| match v.first() {
                Some(AttrArg::Int(n, _, _)) => Some(*n as u64),
                _ => None,
            })
        } else {
            None
        }
    });

    FnInfo {
        key,
        owner_type,
        owner_tparams: owner_tparams.to_vec(),
        is_pub,
        is_trait_impl,
        is_test,
        is_bits,
        is_trusted,
        fuel,
        kind: f.kind,
        name: f.name.name.clone(),
        tparams: fn_tparams,
        params,
        ret,
        clauses: f.clauses.clone(),
        default_failure_frames: f
            .default_failure_frames
            .iter()
            .map(|id| id.name.clone())
            .collect(),
        body: f.body.clone(),
        span: f.span,
    }
}

fn resolve_lemma(
    pkg: &Package,
    l: &LemmaDecl,
    is_pub: bool,
    owner_type: Option<String>,
    owner_tparams: &[ResolvedTParam],
    self_ty: Option<&Ty>,
    diags: &mut DiagBag,
) -> LemmaInfo {
    let tparams = resolve_tparams(pkg, &l.tparams, diags);
    let mut tparam_names: BTreeSet<String> = owner_tparams.iter().map(|p| p.name.clone()).collect();
    for p in &tparams {
        tparam_names.insert(p.name.clone());
    }
    let params = l
        .params
        .iter()
        .map(|p| {
            let ty = if let Some(te) = &p.ty {
                resolve_type_expr(pkg, te, self_ty, &tparam_names, diags)
            } else {
                self_ty.cloned().unwrap_or(Ty::Unknown)
            };
            ResolvedParam {
                mode: p.mode,
                name: p.name.name.clone(),
                ty,
                ty_ast: p.ty.clone(),
                where_clause: p.where_clause.clone(),
                span: p.span,
            }
        })
        .collect();
    let key = match &owner_type {
        Some(ot) => format!("{ot}.{}", l.name.name),
        None => l.name.name.clone(),
    };
    LemmaInfo {
        key,
        owner_type,
        is_pub,
        name: l.name.name.clone(),
        tparams,
        params,
        clauses: l.clauses.clone(),
        body: l.body.clone(),
        span: l.span,
    }
}

pub fn resolve_type_expr(
    pkg: &Package,
    te: &TypeExpr,
    self_ty: Option<&Ty>,
    tparams: &BTreeSet<String>,
    diags: &mut DiagBag,
) -> Ty {
    match te {
        TypeExpr::Option { inner, .. } => {
            Ty::Option(Box::new(resolve_type_expr(pkg, inner, self_ty, tparams, diags)))
        }
        TypeExpr::ErrorUnion { ok, err, .. } => Ty::ErrorUnion {
            ok: Box::new(resolve_type_expr(pkg, ok, self_ty, tparams, diags)),
            err: Box::new(resolve_type_expr(pkg, err, self_ty, tparams, diags)),
        },
        TypeExpr::Slice { elem, .. } => {
            Ty::Slice(Box::new(resolve_type_expr(pkg, elem, self_ty, tparams, diags)))
        }
        TypeExpr::Array { elem, len, .. } => {
            let elem_ty = resolve_type_expr(pkg, elem, self_ty, tparams, diags);
            let mut eval = ComptimeEval::with_params(pkg, tparams);
            let len_val = eval
                .eval_expr(len)
                .unwrap_or_else(|_| ConstVal::Expr(expr_compact(len)));
            Ty::Array {
                elem: Box::new(elem_ty),
                len: len_val,
            }
        }
        TypeExpr::Nom(nom) => resolve_nom_type(pkg, nom, self_ty, tparams, diags),
    }
}

pub fn resolve_nom_type(
    pkg: &Package,
    nom: &NomType,
    self_ty: Option<&Ty>,
    tparams: &BTreeSet<String>,
    diags: &mut DiagBag,
) -> Ty {
    let name = nom.path.dotted();
    if nom.args.is_empty() {
        match name.as_str() {
            "bool" => return Ty::Bool,
            "u8" => return Ty::U8,
            "u16" => return Ty::U16,
            "u32" => return Ty::U32,
            "u64" => return Ty::U64,
            "usize" => return Ty::Usize,
            "i8" => return Ty::I8,
            "i16" => return Ty::I16,
            "i32" => return Ty::I32,
            "i64" => return Ty::I64,
            "f32" => return Ty::F32,
            "f64" => return Ty::F64,
            "int" => return Ty::Int,
            "str" => return Ty::Str,
            "void" => return Ty::Void,
            "Self" => return self_ty.cloned().unwrap_or(Ty::Unknown),
            _ => {}
        }
    }

    if name == "Option" && nom.args.len() == 1 {
        if let TypeArg::Type(t) = &nom.args[0] {
            return Ty::Option(Box::new(resolve_type_expr(pkg, t, self_ty, tparams, diags)));
        }
    }
    if name == "Result" && nom.args.len() == 2 {
        if let (TypeArg::Type(ok), TypeArg::Type(err)) = (&nom.args[0], &nom.args[1]) {
            return Ty::ErrorUnion {
                ok: Box::new(resolve_type_expr(pkg, ok, self_ty, tparams, diags)),
                err: Box::new(resolve_type_expr(pkg, err, self_ty, tparams, diags)),
            };
        }
    }

    if tparams.contains(&name) && nom.args.is_empty() {
        return Ty::TypeParam(name);
    }

    // Look up target generic parameters FIRST so value-index (`ghost`/`const`) args
    // like `Fin[xs.len]` or `Fin[limit]` are NOT falsely resolved as type names (R83).
    let target_tparams: Option<&[ResolvedTParam]> = pkg
        .structs
        .get(&name)
        .map(|s| s.tparams.as_slice())
        .or_else(|| pkg.enums.get(&name).map(|e| e.tparams.as_slice()))
        .or_else(|| pkg.types.get(&name).map(|t| t.tparams.as_slice()));

    let resolved_args: Vec<TyArg> = nom
        .args
        .iter()
        .enumerate()
        .map(|(idx, arg)| {
            let expects_value_arg = target_tparams
                .and_then(|tps| tps.get(idx))
                .is_some_and(|tp| tp.is_const || tp.is_ghost_index);
            match arg {
                TypeArg::Type(te) => {
                    if expects_value_arg {
                        if let TypeExpr::Nom(n) = te {
                            if n.args.is_empty() {
                                let nm = n.path.dotted();
                                if let Some(c) = pkg.consts.get(&nm) {
                                    return TyArg::Const(c.val.clone());
                                }
                                if tparams.contains(&nm) {
                                    return TyArg::Const(ConstVal::Param(nm));
                                }
                                return TyArg::Const(ConstVal::Expr(nm));
                            }
                        }
                    }
                    // Bare path could still be a top-level const (e.g. `Spsc[u32, MAX]`).
                    if let TypeExpr::Nom(n) = te {
                        if n.args.is_empty() {
                            let nm = n.path.dotted();
                            if let Some(c) = pkg.consts.get(&nm) {
                                return TyArg::Const(c.val.clone());
                            }
                        }
                    }
                    TyArg::Type(resolve_type_expr(pkg, te, self_ty, tparams, diags))
                }
                TypeArg::ConstExpr(e) => {
                    let mut eval = ComptimeEval::with_params(pkg, tparams);
                    let v = eval
                        .eval_expr(e)
                        .unwrap_or_else(|_| ConstVal::Expr(expr_compact(e)));
                    TyArg::Const(v)
                }
                TypeArg::IntLit(v, _, _) => TyArg::Const(ConstVal::Int(*v)),
                TypeArg::CharLit(c, _, _) => TyArg::Const(ConstVal::Int(*c as i128)),
                TypeArg::BoolLit(b, _) => TyArg::Const(ConstVal::Bool(*b)),
            }
        })
        .collect();

    if let Some(s) = pkg.structs.get(&name) {
        let fixed_args = coerce_targs_to_params(&s.tparams, resolved_args);
        return Ty::Struct {
            name,
            targs: fixed_args,
            kind: s.kind,
        };
    }
    if let Some(e) = pkg.enums.get(&name) {
        let fixed_args = coerce_targs_to_params(&e.tparams, resolved_args);
        return Ty::Enum {
            name,
            targs: fixed_args,
        };
    }
    if let Some(t) = pkg.types.get(&name) {
        let fixed_args = coerce_targs_to_params(&t.tparams, resolved_args);
        let (ty_map, const_map) = build_subst_maps(&t.tparams, &fixed_args);
        let subst_base = t.base_ty.subst(&ty_map, &const_map);
        if t.refinement.is_some() || !t.tparams.is_empty() {
            return Ty::Refinement {
                name,
                base: Box::new(subst_base),
                targs: fixed_args,
            };
        }
        return subst_base;
    }
    if pkg.caps.contains_key(&name) {
        return Ty::Cap { name };
    }

    // Standard library built-in capability & container names.
    if matches!(
        name.as_str(),
        "Alloc" | "Tasks" | "Net" | "Fs" | "Clock" | "Rng" | "Log" | "Std"
            | "std.net.Net" | "std.time.Clock" | "std.fs.Fs" | "std.alloc.Alloc"
    ) {
        return Ty::Cap { name };
    }
    if matches!(name.as_str(), "Box" | "Vec" | "Chan") {
        return Ty::Struct {
            name,
            targs: resolved_args,
            kind: StructKind::Linear,
        };
    }
    if matches!(
        name.as_str(),
        "Spsc" | "Tx" | "Rx" | "Pool" | "Handle" | "HashMap" | "Ring"
    ) {
        return Ty::Struct {
            name,
            targs: resolved_args,
            kind: StructKind::Plain,
        };
    }
    if matches!(name.as_str(), "AllocErr" | "IoErr" | "Full" | "Progress") {
        return Ty::Enum {
            name,
            targs: Vec::new(),
        };
    }

    diags.push(Diagnostic::new(
        "R001",
        nom.span,
        format!("unresolved type '{name}'"),
    ));
    Ty::Unknown
}

fn coerce_targs_to_params(params: &[ResolvedTParam], args: Vec<TyArg>) -> Vec<TyArg> {
    args.into_iter()
        .enumerate()
        .map(|(i, a)| {
            if params.get(i).is_some_and(|p| p.is_const || p.is_ghost_index) {
                match a {
                    TyArg::Type(Ty::TypeParam(n)) => TyArg::Const(ConstVal::Param(n)),
                    other => other,
                }
            } else {
                a
            }
        })
        .collect()
}

/// Typed hermetic `comptime` evaluator (§4.7) with step & memory quotas (`C001`).
pub struct ComptimeEval<'a> {
    pkg: &'a Package,
    env: BTreeMap<String, ConstVal>,
    sym_params: BTreeSet<String>,
    pub steps: u64,
    pub step_limit: u64,
    pub mem_bytes: usize,
    pub mem_limit: usize,
}

impl<'a> ComptimeEval<'a> {
    pub fn new(pkg: &'a Package) -> Self {
        Self {
            pkg,
            env: BTreeMap::new(),
            sym_params: BTreeSet::new(),
            steps: 0,
            step_limit: DEFAULT_COMPTIME_STEPS,
            mem_bytes: 0,
            mem_limit: DEFAULT_COMPTIME_MEM_BYTES,
        }
    }

    pub fn with_params(pkg: &'a Package, sym_params: &BTreeSet<String>) -> Self {
        let mut s = Self::new(pkg);
        s.sym_params = sym_params.clone();
        s
    }

    pub fn bind(&mut self, name: impl Into<String>, val: ConstVal) {
        self.env.insert(name.into(), val);
    }

    fn tick(&mut self, span: Span) -> Result<(), Diagnostic> {
        self.steps += 1;
        if self.steps > self.step_limit || self.mem_bytes > self.mem_limit {
            return Err(Diagnostic::new(
                "C001",
                span,
                format!(
                    "comptime quota exceeded (steps={}, mem={} B)",
                    self.steps, self.mem_bytes
                ),
            ));
        }
        Ok(())
    }

    pub fn eval_expr(&mut self, expr: &Expr) -> Result<ConstVal, Diagnostic> {
        self.tick(expr.span)?;
        match &expr.kind {
            ExprKind::Lit(Literal::Int(v, _)) => Ok(ConstVal::Int(*v as i128)),
            ExprKind::Lit(Literal::Char(c, _)) => Ok(ConstVal::Int(*c as i128)),
            ExprKind::Lit(Literal::Bool(b)) => Ok(ConstVal::Bool(*b)),
            ExprKind::Paren(inner) => self.eval_expr(inner),
            ExprKind::Ident(id) => {
                if let Some(v) = self.env.get(&id.name) {
                    return Ok(v.clone());
                }
                if let Some(c) = self.pkg.consts.get(&id.name) {
                    return Ok(c.val.clone());
                }
                if self.sym_params.contains(&id.name) {
                    return Ok(ConstVal::Param(id.name.clone()));
                }
                Err(Diagnostic::new(
                    "C001",
                    id.span,
                    format!("non-constant identifier '{}' in comptime expression", id.name),
                ))
            }
            ExprKind::Unary { op, expr: inner } => {
                let v = self.eval_expr(inner)?;
                match (op, v) {
                    (UnaryOp::Neg, ConstVal::Int(n)) => Ok(ConstVal::Int(-n)),
                    (UnaryOp::Not, ConstVal::Bool(b)) => Ok(ConstVal::Bool(!b)),
                    _ => Ok(ConstVal::Expr(expr_compact(expr))),
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.eval_expr(left)?;
                let r = self.eval_expr(right)?;
                match (op, l, r) {
                    (BinOp::Add, ConstVal::Int(a), ConstVal::Int(b)) => {
                        a.checked_add(b).map(ConstVal::Int).ok_or_else(|| {
                            Diagnostic::new("C001", expr.span, "comptime integer overflow")
                        })
                    }
                    (BinOp::Sub, ConstVal::Int(a), ConstVal::Int(b)) => {
                        a.checked_sub(b).map(ConstVal::Int).ok_or_else(|| {
                            Diagnostic::new("C001", expr.span, "comptime integer overflow")
                        })
                    }
                    (BinOp::Mul, ConstVal::Int(a), ConstVal::Int(b)) => {
                        a.checked_mul(b).map(ConstVal::Int).ok_or_else(|| {
                            Diagnostic::new("C001", expr.span, "comptime integer overflow")
                        })
                    }
                    (BinOp::Div, ConstVal::Int(a), ConstVal::Int(b)) => {
                        if b == 0 {
                            Err(Diagnostic::new("C001", expr.span, "comptime division by zero"))
                        } else {
                            Ok(ConstVal::Int(a / b))
                        }
                    }
                    (BinOp::Rem, ConstVal::Int(a), ConstVal::Int(b)) => {
                        if b == 0 {
                            Err(Diagnostic::new("C001", expr.span, "comptime remainder by zero"))
                        } else {
                            Ok(ConstVal::Int(a % b))
                        }
                    }
                    (BinOp::Shl, ConstVal::Int(a), ConstVal::Int(b)) if (0..127).contains(&b) => {
                        Ok(ConstVal::Int(a << (b as u32)))
                    }
                    (BinOp::Shr, ConstVal::Int(a), ConstVal::Int(b)) if (0..127).contains(&b) => {
                        Ok(ConstVal::Int(a >> (b as u32)))
                    }
                    (BinOp::BitAnd, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Int(a & b)),
                    (BinOp::BitOr, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Int(a | b)),
                    (BinOp::BitXor, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Int(a ^ b)),
                    (BinOp::Eq, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Bool(a == b)),
                    (BinOp::Ne, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Bool(a != b)),
                    (BinOp::Lt, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Bool(a < b)),
                    (BinOp::Le, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Bool(a <= b)),
                    (BinOp::Gt, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Bool(a > b)),
                    (BinOp::Ge, ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Bool(a >= b)),
                    (BinOp::And, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok(ConstVal::Bool(a && b)),
                    (BinOp::Or, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok(ConstVal::Bool(a || b)),
                    (BinOp::Imply, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(!a || b))
                    }
                    _ => Ok(ConstVal::Expr(expr_compact(expr))),
                }
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(id) = &callee.kind {
                    // Lossless primitive integer casts like `usize(N)` or `u64(x)`.
                    if matches!(
                        id.name.as_str(),
                        "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64"
                    ) && args.len() == 1
                    {
                        let inner = self.eval_expr(&args[0].expr)?;
                        return match inner {
                            ConstVal::Int(n) => Ok(ConstVal::Int(n)),
                            ConstVal::Param(p) => Ok(ConstVal::Expr(format!("{}({p})", id.name))),
                            other => Ok(other),
                        };
                    }
                    // Invoke comptime fn if present.
                    if let Some(f) = self.pkg.lookup_fn(&id.name) {
                        if f.kind == FnKind::Comptime {
                            if let Some(body) = &f.body {
                                let mut sub = ComptimeEval::new(self.pkg);
                                sub.step_limit = self.step_limit.saturating_sub(self.steps);
                                for (p, a) in f.params.iter().zip(args.iter()) {
                                    let av = self.eval_expr(&a.expr)?;
                                    sub.bind(p.name.clone(), av);
                                }
                                let res = sub.eval_block(body)?;
                                self.steps += sub.steps;
                                return Ok(res);
                            }
                        }
                    }
                }
                Ok(ConstVal::Expr(expr_compact(expr)))
            }
            ExprKind::AtCall { func, args }
                if matches!(func, AtFn::SizeOf | AtFn::AlignOf) && args.len() == 1 =>
            {
                let ty_name = expr_compact(&args[0].expr);
                let ty = match ty_name.as_str() {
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
                    other => {
                        if let Some(s) = self.pkg.structs.get(other) {
                            Ty::Struct {
                                name: s.name.clone(),
                                targs: Vec::new(),
                                kind: s.kind,
                            }
                        } else {
                            Ty::Unknown
                        }
                    }
                };
                if let Some((sz, al)) = self.pkg.layout_of(&ty) {
                    let v = if *func == AtFn::SizeOf { sz } else { al };
                    Ok(ConstVal::Int(v as i128))
                } else {
                    Ok(ConstVal::Expr(expr_compact(expr)))
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                if let ConstVal::Bool(b) = self.eval_expr(cond)? {
                    if b {
                        self.eval_block(then_block)
                    } else {
                        match else_branch.as_ref() {
                            ElseBranch::Block(blk) => self.eval_block(blk),
                            ElseBranch::If(e) => self.eval_expr(e),
                        }
                    }
                } else {
                    Ok(ConstVal::Expr(expr_compact(expr)))
                }
            }
            _ => Ok(ConstVal::Expr(expr_compact(expr))),
        }
    }

    fn eval_block(&mut self, block: &Block) -> Result<ConstVal, Diagnostic> {
        for st in &block.stmts {
            self.tick(block.span)?;
            match st {
                Stmt::Let { pattern, init, .. } => {
                    let v = self.eval_expr(init)?;
                    if let [PatAtom::Path { path, .. }] = pattern.atoms.as_slice() {
                        if let Some(id) = path.as_single() {
                            self.env.insert(id.name.clone(), v);
                        }
                    }
                }
                Stmt::Var { name, init, .. } => {
                    let v = self.eval_expr(init)?;
                    self.env.insert(name.name.clone(), v);
                }
                Stmt::Assign {
                    target, op, value, ..
                } => {
                    if let ExprKind::Ident(id) = &target.kind {
                        let rhs = self.eval_expr(value)?;
                        let new_v = match (op, self.env.get(&id.name), &rhs) {
                            (AssignOp::Assign, _, r) => r.clone(),
                            (AssignOp::AddAssign, Some(ConstVal::Int(a)), ConstVal::Int(b)) => {
                                ConstVal::Int(a + b)
                            }
                            (AssignOp::SubAssign, Some(ConstVal::Int(a)), ConstVal::Int(b)) => {
                                ConstVal::Int(a - b)
                            }
                            _ => rhs,
                        };
                        self.env.insert(id.name.clone(), new_v);
                    }
                }
                Stmt::Return(Some(e), _) => return self.eval_expr(e),
                Stmt::For {
                    var,
                    iter_lo,
                    iter_hi: Some((hi, inclusive)),
                    body,
                    ..
                } => {
                    if let (ConstVal::Int(a), ConstVal::Int(b)) =
                        (self.eval_expr(iter_lo)?, self.eval_expr(hi)?)
                    {
                        let end = if *inclusive { b + 1 } else { b };
                        for i in a..end {
                            self.env.insert(var.name.clone(), ConstVal::Int(i));
                            let _ = self.eval_block(body)?;
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(tail) = &block.tail {
            self.eval_expr(tail)
        } else {
            Ok(ConstVal::Int(0))
        }
    }
}

pub fn expr_compact(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Lit(Literal::Int(_, raw))
        | ExprKind::Lit(Literal::Float(_, raw))
        | ExprKind::Lit(Literal::Char(_, raw))
        | ExprKind::Lit(Literal::Str(_, raw))
        | ExprKind::Lit(Literal::ByteStr(_, raw)) => raw.clone(),
        ExprKind::Lit(Literal::Bool(b)) => b.to_string(),
        ExprKind::Ident(id) => id.name.clone(),
        ExprKind::DotIdent(id) => format!(".{}", id.name),
        ExprKind::Paren(inner) => format!("({})", expr_compact(inner)),
        ExprKind::Field { base, field } => format!("{}.{}", expr_compact(base), field.name),
        ExprKind::Call { callee, args } => {
            let a: Vec<String> = args.iter().map(|x| expr_compact(&x.expr)).collect();
            format!("{}({})", expr_compact(callee), a.join(", "))
        }
        ExprKind::Binary { op, left, right } => {
            format!("{} {} {}", expr_compact(left), op.as_str(), expr_compact(right))
        }
        ExprKind::Unary { op, expr } => format!("{}{}", op.as_str(), expr_compact(expr)),
        _ => "<expr>".into(),
    }
}

/// Load a package directory (`*.bl` files) and resolve it into a `Package`.
pub fn load_package_from_path(
    path: &Path,
    sm: &mut SourceMap,
    is_std: bool,
    diags: &mut DiagBag,
) -> Option<Package> {
    let mut bl_files: Vec<PathBuf> = Vec::new();
    let pkg_name = if path.is_file() {
        bl_files.push(path.to_path_buf());
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("main")
            .to_string()
    } else if path.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("bl") {
                    bl_files.push(p);
                }
            }
        }
        bl_files.sort();
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("main")
            .to_string()
    } else {
        diags.push(Diagnostic::new(
            "R001",
            Span::DUMMY,
            format!("path not found: {}", path.display()),
        ));
        return None;
    };

    if bl_files.is_empty() {
        diags.push(Diagnostic::new(
            "R001",
            Span::DUMMY,
            format!("no .bl source files found in {}", path.display()),
        ));
        return None;
    }

    let mut parsed = Vec::new();
    for file_path in bl_files {
        let src = match fs::read_to_string(&file_path) {
            Ok(s) => s,
            Err(e) => {
                diags.push(Diagnostic::new(
                    "R001",
                    Span::DUMMY,
                    format!("failed to read {}: {e}", file_path.display()),
                ));
                continue;
            }
        };
        let fid = sm.add_file(file_path.display().to_string(), src.clone());
        match parse_file(&src, fid, ParseOptions { is_std }) {
            Ok(ast) => parsed.push((fid, ast)),
            Err(d) => diags.push(d),
        }
    }

    if !diags.is_empty() {
        return None;
    }

    Some(resolve_package(&pkg_name, parsed, is_std, diags))
}

/// Check a package import graph for cycles (DAG rule §1, R010).
pub fn check_import_dag(edges: &BTreeMap<String, Vec<String>>) -> Result<Vec<String>, Diagnostic> {
    let mut visited = BTreeSet::new();
    let mut active = BTreeSet::new();
    let mut order = Vec::new();

    fn dfs(
        node: &str,
        edges: &BTreeMap<String, Vec<String>>,
        visited: &mut BTreeSet<String>,
        active: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) -> Result<(), Diagnostic> {
        if active.contains(node) {
            return Err(Diagnostic::new(
                "R010",
                Span::DUMMY,
                format!("import cycle involving package '{node}'"),
            ));
        }
        if !visited.insert(node.to_string()) {
            return Ok(());
        }
        active.insert(node.to_string());
        if let Some(deps) = edges.get(node) {
            for d in deps {
                dfs(d, edges, visited, active, order)?;
            }
        }
        active.remove(node);
        order.push(node.to_string());
        Ok(())
    }

    for node in edges.keys() {
        dfs(node, edges, &mut visited, &mut active, &mut order)?;
    }
    Ok(order)
}
