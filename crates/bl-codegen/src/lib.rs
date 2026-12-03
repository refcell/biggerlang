use bl_ast::*;
use bl_diag::Span;
use bl_hir::*;
use bl_mir::{CheckKind, MirCert, MirProgram};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Build configuration for native C11 + `cc` code generation (§6.6, §8.3, R73).
#[derive(Debug, Clone)]
pub struct CodegenOptions {
    /// Enable `-O2` optimization (default false = `-O0 -g`).
    pub release: bool,
    /// Allow certified check erasure ONLY when `release == true` and a `MirCert` is supplied (R73).
    pub verified: bool,
    /// Emit a native `main()` test runner invoking all zero-arg `@test` functions.
    pub emit_test_runner: bool,
    /// Emit an object file (`cc -c`) instead of linking an executable (for library packages without `main`).
    pub object_only: bool,
    /// Optional C compiler executable override (defaults to `cc`).
    pub cc: String,
}

impl Default for CodegenOptions {
    fn default() -> Self {
        Self {
            release: false,
            verified: false,
            emit_test_runner: false,
            object_only: false,
            cc: "cc".into(),
        }
    }
}

/// Generated C11 translation unit plus check-elision accounting.
#[derive(Debug, Clone)]
pub struct CodegenOutput {
    pub c_source: String,
    pub total_checks: usize,
    pub elided_checks: usize,
}

/// Result of compiling C11 to a native binary or object file via `cc`.
#[derive(Debug, Clone)]
pub struct BuildArtifact {
    pub output_path: PathBuf,
    pub c_source: String,
    pub total_checks: usize,
    pub elided_checks: usize,
}

/// Emit a complete ISO C11 translation unit from Checked MIR (`MirProgram`).
pub fn emit_c(
    mir: &MirProgram,
    cert: Option<&MirCert>,
    opts: &CodegenOptions,
) -> Result<CodegenOutput, String> {
    let mut cg = Codegen::new(mir, cert, opts);
    cg.emit_program()?;
    let total_checks = cg.total_checks;
    let elided_checks = cg.elided_checks;
    let c_source = cg.finish();
    Ok(CodegenOutput {
        c_source,
        total_checks,
        elided_checks,
    })
}

/// Emit C11 and invoke `cc` to produce a native executable or object file.
pub fn compile_to_binary(
    mir: &MirProgram,
    cert: Option<&MirCert>,
    opts: &CodegenOptions,
    out_path: &Path,
) -> Result<BuildArtifact, String> {
    let emitted = emit_c(mir, cert, opts)?;
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create output dir: {e}"))?;
        }
    }
    let c_path = out_path.with_extension("bl.c");
    fs::write(&c_path, &emitted.c_source).map_err(|e| format!("write C source: {e}"))?;

    let mut cmd = Command::new(&opts.cc);
    cmd.arg("-std=c11")
        .arg("-ffp-contract=off")
        .arg("-fno-fast-math");
    if opts.release {
        cmd.arg("-O2");
    } else {
        cmd.arg("-O0").arg("-g");
    }
    cmd.arg("-Wall")
        .arg("-Wno-unused-function")
        .arg("-Wno-unused-variable")
        .arg("-Wno-unused-but-set-variable")
        .arg("-Wno-parentheses-equality");
    if opts.object_only {
        cmd.arg("-c");
    }
    cmd.arg(&c_path).arg("-o").arg(out_path);
    if !opts.object_only {
        cmd.arg("-lm");
    }

    let output = cmd
        .output()
        .map_err(|e| format!("failed to invoke `{}`: {e}", opts.cc))?;
    let _ = fs::remove_file(&c_path);

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "C compiler `{}` failed (status {}):\n{}\n{}",
            opts.cc, output.status, stdout, stderr
        ));
    }

    Ok(BuildArtifact {
        output_path: out_path.to_path_buf(),
        c_source: emitted.c_source,
        total_checks: emitted.total_checks,
        elided_checks: emitted.elided_checks,
    })
}

/// Variable entry inside a function body.
#[derive(Debug, Clone)]
struct LocalVar {
    c_name: String,
    ty: Ty,
    /// True if passed as C pointer (`inout` parameter).
    is_ptr: bool,
}

struct FnGenCtx {
    ty_map: BTreeMap<String, Ty>,
    const_map: BTreeMap<String, ConstVal>,
    self_ty: Option<Ty>,
    ret_ty: Ty,
    locals: Vec<BTreeMap<String, LocalVar>>,
    defers: Vec<(bool, DeferBody)>,
    tmp_counter: usize,
    indent: usize,
    out: String,
}

impl FnGenCtx {
    fn new(
        ty_map: BTreeMap<String, Ty>,
        const_map: BTreeMap<String, ConstVal>,
        self_ty: Option<Ty>,
        ret_ty: Ty,
    ) -> Self {
        Self {
            ty_map,
            const_map,
            self_ty,
            ret_ty,
            locals: vec![BTreeMap::new()],
            defers: Vec::new(),
            tmp_counter: 0,
            indent: 1,
            out: String::new(),
        }
    }

    fn fresh_tmp(&mut self, prefix: &str) -> String {
        let id = self.tmp_counter;
        self.tmp_counter += 1;
        format!("_bl_{prefix}_{id}")
    }

    fn push_scope(&mut self) {
        self.locals.push(BTreeMap::new());
    }

    fn pop_scope(&mut self) {
        self.locals.pop();
    }

    fn insert_local(&mut self, name: String, var: LocalVar) {
        if let Some(top) = self.locals.last_mut() {
            top.insert(name, var);
        }
    }

    fn lookup_local(&self, name: &str) -> Option<&LocalVar> {
        for scope in self.locals.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v);
            }
        }
        None
    }

    fn emit_line(&mut self, line: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(line);
        self.out.push('\n');
    }
}

struct Codegen<'a> {
    mir: &'a MirProgram,
    pkg: &'a Package,
    cert: Option<&'a MirCert>,
    opts: &'a CodegenOptions,

    /// Topologically emitted C typedef definitions.
    emitted_types: BTreeSet<String>,
    type_defs: String,

    /// Emitted function prototypes and bodies.
    emitted_fns: BTreeSet<String>,
    fn_decls: String,
    fn_defs: String,

    /// Worklist of monomorphized functions to emit.
    fn_queue: Vec<(String, BTreeMap<String, Ty>, BTreeMap<String, ConstVal>, Option<Ty>)>,
    queued_fn_c_names: BTreeSet<String>,

    /// Accounting of runtime safety checks.
    total_checks: usize,
    elided_checks: usize,
}

impl<'a> Codegen<'a> {
    fn new(mir: &'a MirProgram, cert: Option<&'a MirCert>, opts: &'a CodegenOptions) -> Self {
        Self {
            mir,
            pkg: &mir.pkg,
            cert,
            opts,
            emitted_types: BTreeSet::new(),
            type_defs: String::new(),
            emitted_fns: BTreeSet::new(),
            fn_decls: String::new(),
            fn_defs: String::new(),
            fn_queue: Vec::new(),
            queued_fn_c_names: BTreeSet::new(),
            total_checks: 0,
            elided_checks: 0,
        }
    }

    /// Returns true ONLY when `--release --verified` is active and the check at `(span, kind)` is certified!
    fn check_or_elide(&mut self, span: Span, kind: CheckKind) -> bool {
        self.total_checks += 1;
        if self.opts.release && self.opts.verified {
            if let Some(cert) = self.cert {
                if let Some(cid) = self.mir.check_id_at(span, kind) {
                    if cert.is_check_certified(cid) {
                        self.elided_checks += 1;
                        return true;
                    }
                }
            }
        }
        false
    }

    fn emit_program(&mut self) -> Result<(), String> {
        // 1. Emit all non-generic enums and caps upfront.
        for e in self.pkg.enums.values() {
            if e.tparams.iter().all(|tp| tp.is_ghost_index) {
                let ty = Ty::Enum {
                    name: e.name.clone(),
                    targs: vec![],
                };
                self.ensure_c_type(&ty)?;
            }
        }
        for c in self.pkg.caps.values() {
            let ty = Ty::Cap {
                name: c.name.clone(),
            };
            self.ensure_c_type(&ty)?;
        }
        // Emit non-generic structs upfront.
        for s in self.pkg.structs.values() {
            if s.tparams.iter().all(|tp| tp.is_ghost_index) {
                let ty = Ty::Struct {
                    name: s.name.clone(),
                    targs: vec![],
                    kind: s.kind,
                };
                self.ensure_c_type(&ty)?;
            }
        }

        // 2. Seed worklist with all non-generic executable functions (ghost index params are QTT-0 erased!).
        for f in &self.pkg.funcs {
            if f.kind == FnKind::Ghost || f.body.is_none() {
                continue;
            }
            let has_real_owner_tparams = f
                .owner_tparams
                .iter()
                .any(|tp| !tp.is_ghost_index);
            let has_real_fn_tparams = f.tparams.iter().any(|tp| !tp.is_ghost_index);
            if has_real_owner_tparams || has_real_fn_tparams {
                continue;
            }
            let self_ty = f.owner_type.as_ref().and_then(|on| {
                self.pkg.structs.get(on).map(|s| Ty::Struct {
                    name: s.name.clone(),
                    targs: vec![],
                    kind: s.kind,
                })
            });
            self.enqueue_fn(&f.key, BTreeMap::new(), BTreeMap::new(), self_ty);
        }

        // 3. Process monomorphization worklist until fixed point.
        while let Some((fn_key, ty_map, const_map, self_ty)) = self.fn_queue.pop() {
            self.emit_fn_instance(&fn_key, ty_map, const_map, self_ty)?;
        }

        Ok(())
    }

    fn finish(self) -> String {
        let mut out = String::with_capacity(self.type_defs.len() + self.fn_defs.len() + 8192);
        out.push_str(C_PRELUDE);

        // Emit package-level integer/bool constants.
        out.push_str("\n/* === Package constants === */\n");
        for c in self.pkg.consts.values() {
            if let Some(v) = c.val.as_i128() {
                let cty = match c.ty.unrefine() {
                    Ty::U8 => "uint8_t",
                    Ty::U16 => "uint16_t",
                    Ty::U32 => "uint32_t",
                    Ty::U64 | Ty::Usize => "uint64_t",
                    Ty::I8 => "int8_t",
                    Ty::I16 => "int16_t",
                    Ty::I32 => "int32_t",
                    Ty::I64 => "int64_t",
                    _ => "int64_t",
                };
                let lit = format_c_int_lit(v, c.ty.unrefine());
                let _ = writeln!(out, "static const {cty} bl_const_{} = {lit};", mangle_ident(&c.name));
            } else if let ConstVal::Bool(b) = c.val {
                let _ = writeln!(
                    out,
                    "static const bool bl_const_{} = {};",
                    mangle_ident(&c.name),
                    if b { "true" } else { "false" }
                );
            }
        }

        out.push_str("\n/* === Types === */\n");
        out.push_str(&self.type_defs);
        out.push_str("\n/* === Function prototypes === */\n");
        out.push_str(&self.fn_decls);
        out.push_str("\n/* === Function definitions === */\n");
        out.push_str(&self.fn_defs);

        // Emit entry point if requested and not object_only.
        if !self.opts.object_only {
            if self.opts.emit_test_runner {
                out.push_str("\n/* === Native @test runner === */\nint main(void) {\n");
                let mut count = 0usize;
                for f in &self.pkg.funcs {
                    if f.is_test && f.params.is_empty() && f.body.is_some() {
                        let cname = self.fn_c_name(&f.key, &BTreeMap::new(), &BTreeMap::new());
                        let _ = writeln!(out, "    {cname}();");
                        let _ = writeln!(out, "    printf(\"test {} ... ok\\n\");", f.name);
                        count += 1;
                    }
                }
                let _ = writeln!(out, "    printf(\"passed {count} native tests\\n\");");
                out.push_str("    return 0;\n}\n");
            } else if let Some(main_fn) = self.pkg.lookup_fn("main") {
                if main_fn.params.is_empty() && main_fn.body.is_some() {
                    let cname = self.fn_c_name(&main_fn.key, &BTreeMap::new(), &BTreeMap::new());
                    out.push_str("\nint main(void) {\n");
                    match main_fn.ret.ty.unrefine() {
                        Ty::Void => {
                            let _ = writeln!(out, "    {cname}();");
                            out.push_str("    return 0;\n");
                        }
                        Ty::I32 | Ty::I64 | Ty::U32 | Ty::U64 | Ty::Usize => {
                            let _ = writeln!(out, "    return (int){cname}();");
                        }
                        _ => {
                            let _ = writeln!(out, "    (void){cname}();");
                            out.push_str("    return 0;\n");
                        }
                    }
                    out.push_str("}\n");
                }
            }
        }

        out
    }

    fn fn_c_name(
        &self,
        fn_key: &str,
        ty_map: &BTreeMap<String, Ty>,
        const_map: &BTreeMap<String, ConstVal>,
    ) -> String {
        let mut s = format!("bl_fn_{}", mangle_ident(fn_key));
        if let Some(f) = self.pkg.lookup_fn(fn_key) {
            for tp in f.owner_tparams.iter().chain(f.tparams.iter()) {
                if tp.is_ghost_index {
                    // QTT-0 erased!
                    continue;
                }
                if tp.is_const {
                    if let Some(cv) = const_map.get(&tp.name) {
                        let _ = write!(s, "_c{}", mangle_ident(&cv.display()));
                    }
                } else if let Some(t) = ty_map.get(&tp.name) {
                    let _ = write!(s, "_t{}", mangle_ty(t));
                }
            }
        }
        s
    }

    fn enqueue_fn(
        &mut self,
        fn_key: &str,
        ty_map: BTreeMap<String, Ty>,
        const_map: BTreeMap<String, ConstVal>,
        self_ty: Option<Ty>,
    ) -> String {
        let cname = self.fn_c_name(fn_key, &ty_map, &const_map);
        if self.queued_fn_c_names.insert(cname.clone()) {
            self.fn_queue
                .push((fn_key.to_string(), ty_map, const_map, self_ty));
        }
        cname
    }

    /// Ensure the C type for `ty` is emitted and return its C type spelling.
    fn ensure_c_type(&mut self, ty: &Ty) -> Result<String, String> {
        let ty = ty.unrefine();
        match ty {
            Ty::Void | Ty::Never => Ok("void".into()),
            Ty::Bool => Ok("bool".into()),
            Ty::U8 => Ok("uint8_t".into()),
            Ty::U16 => Ok("uint16_t".into()),
            Ty::U32 => Ok("uint32_t".into()),
            Ty::U64 | Ty::Usize => Ok("uint64_t".into()),
            Ty::I8 => Ok("int8_t".into()),
            Ty::I16 => Ok("int16_t".into()),
            Ty::I32 => Ok("int32_t".into()),
            Ty::I64 | Ty::Int | Ty::IntLit => Ok("int64_t".into()),
            Ty::F32 => Ok("float".into()),
            Ty::F64 | Ty::FloatLit => Ok("double".into()),
            Ty::Str => Ok("bl_str".into()),
            Ty::Cap { name } => {
                let cname = format!("bl_cap_{}", mangle_ident(name));
                if self.emitted_types.insert(cname.clone()) {
                    let _ = writeln!(self.type_defs, "typedef struct {{ uint8_t _opaque; }} {cname};");
                }
                Ok(cname)
            }
            Ty::Slice(elem) => {
                let elem_c = self.ensure_c_type(elem)?;
                let cname = format!("bl_slice_{}", mangle_ty(elem));
                if self.emitted_types.insert(cname.clone()) {
                    let _ = writeln!(
                        self.type_defs,
                        "typedef struct {{ {elem_c} *ptr; uint64_t len; }} {cname};"
                    );
                }
                Ok(cname)
            }
            Ty::Array { elem, len } => {
                let n = self
                    .eval_const_len(len)
                    .ok_or_else(|| format!("unresolved array length '{}'", len.display()))?;
                let elem_c = self.ensure_c_type(elem)?;
                let cname = format!("bl_arr_{}_{n}", mangle_ty(elem));
                if self.emitted_types.insert(cname.clone()) {
                    let arr_n = n.max(1);
                    let _ = writeln!(
                        self.type_defs,
                        "typedef struct {{ {elem_c} data[{arr_n}]; }} {cname};"
                    );
                }
                Ok(cname)
            }
            Ty::Option(inner) => {
                let inner_c = self.ensure_c_type(inner)?;
                let cname = format!("bl_opt_{}", mangle_ty(inner));
                if self.emitted_types.insert(cname.clone()) {
                    if inner_c == "void" {
                        let _ = writeln!(self.type_defs, "typedef struct {{ bool is_some; }} {cname};");
                    } else {
                        let _ = writeln!(
                            self.type_defs,
                            "typedef struct {{ bool is_some; {inner_c} val; }} {cname};"
                        );
                    }
                }
                Ok(cname)
            }
            Ty::ErrorUnion { ok, err } => {
                let ok_c = self.ensure_c_type(ok)?;
                let err_c = self.ensure_c_type(err)?;
                let cname = format!("bl_res_{}__{}", mangle_ty(ok), mangle_ty(err));
                if self.emitted_types.insert(cname.clone()) {
                    if ok_c == "void" {
                        let _ = writeln!(
                            self.type_defs,
                            "typedef struct {{ bool is_ok; {err_c} err; }} {cname};"
                        );
                    } else {
                        let _ = writeln!(
                            self.type_defs,
                            "typedef struct {{ bool is_ok; union {{ {ok_c} ok; {err_c} err; }} u; }} {cname};"
                        );
                    }
                }
                Ok(cname)
            }
            Ty::Enum { name, targs } => {
                let einfo = self
                    .pkg
                    .enums
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("unknown enum '{name}'"))?;
                let (tm, cm) = build_subst_maps(&einfo.tparams, targs);
                let cname = self.enum_c_name(&einfo, &tm, &cm);
                if self.emitted_types.insert(cname.clone()) {
                    let has_payload = einfo.variants.iter().any(|v| v.payload.is_some());
                    let mut tag_lines = String::new();
                    for (idx, v) in einfo.variants.iter().enumerate() {
                        let _ = writeln!(
                            tag_lines,
                            "    {cname}_TAG_{} = {idx},",
                            mangle_ident(&v.name)
                        );
                    }
                    let _ = writeln!(self.type_defs, "enum {cname}_tag {{\n{tag_lines}}};");
                    if !has_payload {
                        let _ = writeln!(self.type_defs, "typedef uint32_t {cname};");
                    } else {
                        let mut union_fields = String::new();
                        for v in &einfo.variants {
                            if let Some(pt) = &v.payload {
                                let sub_pt = pt.subst(&tm, &cm);
                                let pt_c = self.ensure_c_type(&sub_pt)?;
                                if pt_c != "void" {
                                    let _ = writeln!(
                                        union_fields,
                                        "        {pt_c} v_{};",
                                        mangle_ident(&v.name)
                                    );
                                }
                            }
                        }
                        let _ = writeln!(
                            self.type_defs,
                            "typedef struct {{ uint32_t tag; union {{ uint8_t _empty;\n{union_fields}    }} u; }} {cname};"
                        );
                    }
                }
                Ok(cname)
            }
            Ty::Struct { name, targs, .. } => {
                let sinfo = self
                    .pkg
                    .structs
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("unknown struct '{name}'"))?;
                let (tm, cm) = build_subst_maps(&sinfo.tparams, targs);
                let cname = self.struct_c_name(&sinfo, &tm, &cm);
                if self.emitted_types.insert(cname.clone()) {
                    let mut fields_str = String::new();
                    let mut emitted_any = false;
                    for f in &sinfo.fields {
                        if f.is_ghost {
                            // Ghost fields are completely erased (G006, 0 bytes)!
                            continue;
                        }
                        let fty = f.ty.subst(&tm, &cm);
                        let fc = self.ensure_c_type(&fty)?;
                        if fc != "void" {
                            let _ = writeln!(fields_str, "    {fc} f_{};", mangle_ident(&f.name));
                            emitted_any = true;
                        }
                    }
                    if !emitted_any {
                        fields_str.push_str("    uint8_t _empty;\n");
                    }
                    let _ = writeln!(self.type_defs, "typedef struct {{\n{fields_str}}} {cname};");
                }
                Ok(cname)
            }
            other => Err(format!("cannot lower type '{}' to C11", other.display())),
        }
    }

    fn struct_c_name(
        &self,
        sinfo: &StructInfo,
        ty_map: &BTreeMap<String, Ty>,
        const_map: &BTreeMap<String, ConstVal>,
    ) -> String {
        let mut s = format!("bl_struct_{}", mangle_ident(&sinfo.name));
        for tp in &sinfo.tparams {
            if tp.is_ghost_index {
                // QTT-0 erased: SliceOf[u64, xs.len] and SliceOf[u64, n] share the exact same C struct!
                continue;
            }
            if tp.is_const {
                if let Some(cv) = const_map.get(&tp.name) {
                    let _ = write!(s, "_c{}", mangle_ident(&cv.display()));
                }
            } else if let Some(t) = ty_map.get(&tp.name) {
                let _ = write!(s, "_t{}", mangle_ty(t));
            }
        }
        s
    }

    fn enum_c_name(
        &self,
        einfo: &EnumInfo,
        ty_map: &BTreeMap<String, Ty>,
        const_map: &BTreeMap<String, ConstVal>,
    ) -> String {
        let mut s = format!("bl_enum_{}", mangle_ident(&einfo.name));
        for tp in &einfo.tparams {
            if tp.is_ghost_index {
                continue;
            }
            if tp.is_const {
                if let Some(cv) = const_map.get(&tp.name) {
                    let _ = write!(s, "_c{}", mangle_ident(&cv.display()));
                }
            } else if let Some(t) = ty_map.get(&tp.name) {
                let _ = write!(s, "_t{}", mangle_ty(t));
            }
        }
        s
    }

    fn eval_const_len(&self, c: &ConstVal) -> Option<usize> {
        match c {
            ConstVal::Int(v) if *v >= 0 => Some(*v as usize),
            ConstVal::Param(p) | ConstVal::Expr(p) => {
                if let Some(ci) = self.pkg.consts.get(p) {
                    return ci.val.as_i128().and_then(|v| usize::try_from(v).ok());
                }
                if let Some(inner) = p.strip_prefix("usize(").and_then(|s| s.strip_suffix(')')) {
                    if let Ok(v) = inner.trim().parse::<usize>() {
                        return Some(v);
                    }
                    if let Some(ci) = self.pkg.consts.get(inner.trim()) {
                        return ci.val.as_i128().and_then(|v| usize::try_from(v).ok());
                    }
                }
                p.trim().parse::<usize>().ok()
            }
            _ => None,
        }
    }

    fn resolve_ty_in_ctx(&self, ty: &Ty, ctx: &FnGenCtx) -> Ty {
        let sub = ty.subst(&ctx.ty_map, &ctx.const_map);
        match sub {
            Ty::Struct { name, targs, kind } if name == "Self" => {
                ctx.self_ty.clone().unwrap_or(Ty::Struct { name, targs, kind })
            }
            Ty::Array { elem, len } => {
                let resolved_elem = self.resolve_ty_in_ctx(&elem, ctx);
                let resolved_len = match &len {
                    ConstVal::Param(p) | ConstVal::Expr(p) => {
                        if let Some(v) = ctx.const_map.get(p) {
                            v.clone()
                        } else if let Some(inner) = p.strip_prefix("usize(").and_then(|s| s.strip_suffix(')')) {
                            if let Some(v) = ctx.const_map.get(inner.trim()) {
                                v.clone()
                            } else if let Some(ci) = self.pkg.consts.get(inner.trim()) {
                                ci.val.clone()
                            } else {
                                len
                            }
                        } else if let Some(ci) = self.pkg.consts.get(p) {
                            ci.val.clone()
                        } else {
                            len
                        }
                    }
                    _ => len,
                };
                Ty::Array {
                    elem: Box::new(resolved_elem),
                    len: resolved_len,
                }
            }
            Ty::Option(inner) => Ty::Option(Box::new(self.resolve_ty_in_ctx(&inner, ctx))),
            Ty::Slice(inner) => Ty::Slice(Box::new(self.resolve_ty_in_ctx(&inner, ctx))),
            Ty::ErrorUnion { ok, err } => Ty::ErrorUnion {
                ok: Box::new(self.resolve_ty_in_ctx(&ok, ctx)),
                err: Box::new(self.resolve_ty_in_ctx(&err, ctx)),
            },
            Ty::Refinement { name, base, targs } => Ty::Refinement {
                name,
                base: Box::new(self.resolve_ty_in_ctx(&base, ctx)),
                targs,
            },
            other => other,
        }
    }

    fn emit_fn_instance(
        &mut self,
        fn_key: &str,
        ty_map: BTreeMap<String, Ty>,
        const_map: BTreeMap<String, ConstVal>,
        self_ty: Option<Ty>,
    ) -> Result<(), String> {
        let cname = self.fn_c_name(fn_key, &ty_map, &const_map);
        if !self.emitted_fns.insert(cname.clone()) {
            return Ok(());
        }
        let fn_info = self
            .pkg
            .lookup_fn(fn_key)
            .cloned()
            .ok_or_else(|| format!("missing function '{fn_key}'"))?;
        let body = match &fn_info.body {
            Some(b) => b.clone(),
            None => return Ok(()),
        };

        let mut ctx = FnGenCtx::new(
            ty_map,
            const_map,
            self_ty.clone(),
            Ty::Void,
        );
        let ret_ty = self.resolve_ty_in_ctx(&fn_info.ret.ty, &ctx);
        ctx.ret_ty = ret_ty.clone();

        let ret_c = if fn_info.ret.mode == RetMode::Inout {
            format!("{}*", self.ensure_c_type(&ret_ty)?)
        } else {
            self.ensure_c_type(&ret_ty)?
        };

        let mut param_sigs = Vec::new();
        for p in &fn_info.params {
            let pty = if p.name == "self" {
                self_ty
                    .clone()
                    .unwrap_or_else(|| self.resolve_ty_in_ctx(&p.ty, &ctx))
            } else {
                self.resolve_ty_in_ctx(&p.ty, &ctx)
            };
            let pc = self.ensure_c_type(&pty)?;
            let is_ptr = p.mode == Mode::Inout || p.mode == Mode::Cap;
            let local_c = format!("v_{}", mangle_ident(&p.name));
            if is_ptr {
                param_sigs.push(format!("{pc} *{local_c}"));
            } else {
                param_sigs.push(format!("{pc} {local_c}"));
            }
            ctx.insert_local(
                p.name.clone(),
                LocalVar {
                    c_name: local_c,
                    ty: pty,
                    is_ptr,
                },
            );
        }
        let params_str = if param_sigs.is_empty() {
            "void".to_string()
        } else {
            param_sigs.join(", ")
        };

        let proto = format!("static {ret_c} {cname}({params_str})");
        let _ = writeln!(self.fn_decls, "{proto};");

        // Emit body statements & return value!
        let expected_ret = match &ret_ty {
            Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
            other => other.clone(),
        };
        let tail_val = self.emit_block(&mut ctx, &body, Some(&expected_ret))?;

        // Emit normal-exit defers and return.
        self.emit_defers(&mut ctx, false)?;
        match &ret_ty {
            Ty::Void => {
                // Nothing to return.
            }
            Ty::ErrorUnion { ok, .. } => {
                let res_c = self.ensure_c_type(&ret_ty)?;
                if matches!(ok.unrefine(), Ty::Void) {
                    ctx.emit_line(&format!("return ({res_c}){{ .is_ok = true }};"));
                } else if let Some((val_c, _)) = tail_val {
                    ctx.emit_line(&format!(
                        "return ({res_c}){{ .is_ok = true, .u.ok = {val_c} }};"
                    ));
                }
            }
            _ => {
                if let Some((val_c, _)) = tail_val {
                    ctx.emit_line(&format!("return {val_c};"));
                }
            }
        }

        let _ = writeln!(self.fn_defs, "{proto} {{\n{}}}\n", ctx.out);
        Ok(())
    }

    fn emit_defers(&mut self, ctx: &mut FnGenCtx, is_err_exit: bool) -> Result<(), String> {
        let defers = ctx.defers.clone();
        for (is_err_only, dbody) in defers.iter().rev() {
            if *is_err_only && !is_err_exit {
                continue;
            }
            match dbody {
                DeferBody::Block(b) => {
                    self.emit_block(ctx, b, None)?;
                }
                DeferBody::Expr(e) => {
                    let (ec, _) = self.emit_expr(ctx, e, None)?;
                    if !ec.is_empty() {
                        ctx.emit_line(&format!("(void)({ec});"));
                    }
                }
            }
        }
        Ok(())
    }

    fn emit_block(
        &mut self,
        ctx: &mut FnGenCtx,
        block: &Block,
        expected_ty: Option<&Ty>,
    ) -> Result<Option<(String, Ty)>, String> {
        ctx.push_scope();
        let n = block.stmts.len();
        let mut last_val: Option<(String, Ty)> = None;
        for (idx, st) in block.stmts.iter().enumerate() {
            let is_last = idx + 1 == n && block.tail.is_none();
            if is_last {
                match st {
                    Stmt::If { .. } | Stmt::Match { .. } | Stmt::Block(_) => {
                        if let Some(et) = expected_ty {
                            if !matches!(et.unrefine(), Ty::Void | Ty::Never) {
                                last_val = self.emit_value_stmt(ctx, st, et)?;
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
            }
            self.emit_stmt(ctx, st)?;
        }
        if let Some(tail) = &block.tail {
            let (v, t) = self.emit_expr(ctx, tail, expected_ty)?;
            last_val = Some((v, t));
        }
        ctx.pop_scope();
        Ok(last_val)
    }

    fn emit_value_stmt(
        &mut self,
        ctx: &mut FnGenCtx,
        st: &Stmt,
        expected_ty: &Ty,
    ) -> Result<Option<(String, Ty)>, String> {
        let cty = self.ensure_c_type(expected_ty)?;
        let res = ctx.fresh_tmp("val");
        ctx.emit_line(&format!("{cty} {res};"));
        self.emit_stmt_into(ctx, st, &res, expected_ty)?;
        Ok(Some((res, expected_ty.clone())))
    }

    fn emit_stmt_into(
        &mut self,
        ctx: &mut FnGenCtx,
        st: &Stmt,
        dest: &str,
        expected_ty: &Ty,
    ) -> Result<(), String> {
        match st {
            Stmt::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let (cond_c, _) = self.emit_expr(ctx, cond, Some(&Ty::Bool))?;
                ctx.emit_line(&format!("if ({cond_c}) {{"));
                ctx.indent += 1;
                if let Some((v, _)) = self.emit_block(ctx, then_block, Some(expected_ty))? {
                    ctx.emit_line(&format!("{dest} = {v};"));
                }
                ctx.indent -= 1;
                if let Some(eb) = else_branch {
                    ctx.emit_line("} else {");
                    ctx.indent += 1;
                    match eb {
                        StmtElse::Block(b) => {
                            if let Some((v, _)) = self.emit_block(ctx, b, Some(expected_ty))? {
                                ctx.emit_line(&format!("{dest} = {v};"));
                            }
                        }
                        StmtElse::If(nested) => {
                            self.emit_stmt_into(ctx, nested, dest, expected_ty)?;
                        }
                    }
                    ctx.indent -= 1;
                }
                ctx.emit_line("}");
                Ok(())
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => self.emit_match(ctx, scrutinee, arms, Some((dest, expected_ty))),
            Stmt::Block(b) => {
                ctx.emit_line("{");
                ctx.indent += 1;
                if let Some((v, _)) = self.emit_block(ctx, b, Some(expected_ty))? {
                    ctx.emit_line(&format!("{dest} = {v};"));
                }
                ctx.indent -= 1;
                ctx.emit_line("}");
                Ok(())
            }
            _ => {
                self.emit_stmt(ctx, st)?;
                Ok(())
            }
        }
    }

    fn emit_stmt(&mut self, ctx: &mut FnGenCtx, st: &Stmt) -> Result<(), String> {
        match st {
            Stmt::Let { is_ghost: true, .. } | Stmt::Var { is_ghost: true, .. } => {
                // Ghost statements are erased completely (G006).
                Ok(())
            }
            Stmt::Let {
                pattern,
                ty,
                init,
                else_block,
                ..
            } => {
                let ann_ty = ty
                    .as_ref()
                    .map(|te| self.resolve_type_expr_in_ctx(te, ctx));
                let (val_c, val_ty) = self.emit_expr(ctx, init, ann_ty.as_ref())?;
                let bind_ty = ann_ty.unwrap_or(val_ty);
                if let Some(eb) = else_block {
                    let scr_tmp = ctx.fresh_tmp("let");
                    let scr_c = self.ensure_c_type(&bind_ty)?;
                    ctx.emit_line(&format!("{scr_c} {scr_tmp} = {val_c};"));
                    let cond = self.emit_pat_cond(ctx, pattern, &scr_tmp, &bind_ty)?;
                    ctx.emit_line(&format!("if (!({cond})) {{"));
                    ctx.indent += 1;
                    self.emit_block(ctx, eb, None)?;
                    ctx.indent -= 1;
                    ctx.emit_line("}");
                    self.emit_pat_binds(ctx, pattern, &scr_tmp, &bind_ty)?;
                } else {
                    self.emit_pat_binds_from_expr(ctx, pattern, &val_c, &bind_ty)?;
                }
                Ok(())
            }
            Stmt::Var {
                name, ty, init, ..
            } => {
                let ann_ty = ty
                    .as_ref()
                    .map(|te| self.resolve_type_expr_in_ctx(te, ctx));
                let (val_c, val_ty) = self.emit_expr(ctx, init, ann_ty.as_ref())?;
                let var_ty = ann_ty.unwrap_or(val_ty);
                let cty = self.ensure_c_type(&var_ty)?;
                let cname = format!("v_{}_{}", mangle_ident(&name.name), ctx.tmp_counter);
                ctx.tmp_counter += 1;
                ctx.emit_line(&format!("{cty} {cname} = {val_c};"));
                ctx.insert_local(
                    name.name.clone(),
                    LocalVar {
                        c_name: cname,
                        ty: var_ty,
                        is_ptr: false,
                    },
                );
                Ok(())
            }
            Stmt::Assign {
                target,
                op,
                value,
                span,
            } => {
                let (lhs_c, lhs_ty) = self.emit_place(ctx, target)?;
                let (rhs_c, _) = self.emit_expr(ctx, value, Some(&lhs_ty))?;
                match op {
                    AssignOp::Assign => {
                        ctx.emit_line(&format!("{lhs_c} = {rhs_c};"));
                    }
                    _ => {
                        let binop = op.to_binop().unwrap();
                        let res_c = self.emit_checked_binop(
                            ctx,
                            binop,
                            &lhs_c,
                            &rhs_c,
                            &lhs_ty,
                            *span,
                        )?;
                        ctx.emit_line(&format!("{lhs_c} = {res_c};"));
                    }
                }
                Ok(())
            }
            Stmt::Expr { expr, .. } => {
                // Skip pure ghost/lemma calls if any.
                if let ExprKind::Call { callee, .. } = &expr.kind {
                    if let ExprKind::Ident(id) = &callee.kind {
                        if self.pkg.lemmas.iter().any(|l| l.name == id.name) {
                            return Ok(());
                        }
                        if let Some(f) = self.pkg.lookup_fn(&id.name) {
                            if f.kind == FnKind::Ghost {
                                return Ok(());
                            }
                        }
                    }
                }
                let (ec, et) = self.emit_expr(ctx, expr, None)?;
                if !ec.is_empty() {
                    if matches!(et.unrefine(), Ty::Void | Ty::Never) {
                        ctx.emit_line(&format!("{ec};"));
                    } else {
                        ctx.emit_line(&format!("(void)({ec});"));
                    }
                }
                Ok(())
            }
            Stmt::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let (cond_c, _) = self.emit_expr(ctx, cond, Some(&Ty::Bool))?;
                ctx.emit_line(&format!("if ({cond_c}) {{"));
                ctx.indent += 1;
                self.emit_block(ctx, then_block, None)?;
                ctx.indent -= 1;
                if let Some(eb) = else_branch {
                    ctx.emit_line("} else {");
                    ctx.indent += 1;
                    match eb {
                        StmtElse::Block(b) => {
                            self.emit_block(ctx, b, None)?;
                        }
                        StmtElse::If(nested) => {
                            self.emit_stmt(ctx, nested)?;
                        }
                    }
                    ctx.indent -= 1;
                }
                ctx.emit_line("}");
                Ok(())
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => self.emit_match(ctx, scrutinee, arms, None),
            Stmt::Block(b) => {
                ctx.emit_line("{");
                ctx.indent += 1;
                self.emit_block(ctx, b, None)?;
                ctx.indent -= 1;
                ctx.emit_line("}");
                Ok(())
            }
            Stmt::While {
                cond,
                decreases,
                bound,
                body,
                span,
                ..
            } => {
                let elided = self.check_or_elide(*span, CheckKind::LoopFuel);
                let fuel_var = ctx.fresh_tmp("fuel");
                if !elided {
                    if let Some(b_expr) = bound {
                        let (bc, _) = self.emit_expr(ctx, b_expr, Some(&Ty::Usize))?;
                        ctx.emit_line(&format!("uint64_t {fuel_var} = (uint64_t)({bc});"));
                    } else if let Some(d_expr) = decreases {
                        let (dc, _) = self.emit_expr(ctx, d_expr, Some(&Ty::I64))?;
                        ctx.emit_line(&format!(
                            "int64_t {fuel_var}_init = (int64_t)({dc}); uint64_t {fuel_var} = {fuel_var}_init > 0 ? (uint64_t){fuel_var}_init : 0;"
                        ));
                    } else {
                        ctx.emit_line(&format!("uint64_t {fuel_var} = 1000000ULL;"));
                    }
                }
                ctx.emit_line("while (true) {");
                ctx.indent += 1;
                let (cond_c, _) = self.emit_expr(ctx, cond, Some(&Ty::Bool))?;
                ctx.emit_line(&format!("if (!({cond_c})) break;"));
                if !elided {
                    ctx.emit_line(&format!(
                        "if ({fuel_var} == 0) bl_trap(\"while loop fuel exhausted\", {});",
                        span.start
                    ));
                    ctx.emit_line(&format!("{fuel_var}--;"));
                }
                self.emit_block(ctx, body, None)?;
                ctx.indent -= 1;
                ctx.emit_line("}");
                Ok(())
            }
            Stmt::For {
                var,
                iter_lo,
                iter_hi,
                body,
                ..
            } => {
                if let Some((hi_expr, inclusive)) = iter_hi {
                    let (lo_c, lo_ty) = self.emit_expr(ctx, iter_lo, Some(&Ty::Usize))?;
                    let loop_ty = if lo_ty.is_machine_int() {
                        lo_ty
                    } else {
                        Ty::Usize
                    };
                    let (hi_c, _) = self.emit_expr(ctx, hi_expr, Some(&loop_ty))?;
                    let cty = self.ensure_c_type(&loop_ty)?;
                    let hi_tmp = ctx.fresh_tmp("hi");
                    let ivar = format!("v_{}_{}", mangle_ident(&var.name), ctx.tmp_counter);
                    ctx.tmp_counter += 1;
                    let cmp = if *inclusive { "<=" } else { "<" };
                    ctx.emit_line(&format!("{cty} {hi_tmp} = {hi_c};"));
                    ctx.emit_line(&format!(
                        "for ({cty} {ivar} = {lo_c}; {ivar} {cmp} {hi_tmp}; {ivar}++) {{"
                    ));
                    ctx.indent += 1;
                    ctx.push_scope();
                    ctx.insert_local(
                        var.name.clone(),
                        LocalVar {
                            c_name: ivar,
                            ty: loop_ty,
                            is_ptr: false,
                        },
                    );
                    self.emit_block(ctx, body, None)?;
                    ctx.pop_scope();
                    ctx.indent -= 1;
                    ctx.emit_line("}");
                } else {
                    // Iterate over slice or array elements.
                    let (iter_c, iter_ty) = self.emit_expr(ctx, iter_lo, None)?;
                    let (elem_ty, len_expr, idx_expr) = match iter_ty.unrefine() {
                        Ty::Slice(e) => (
                            e.as_ref().clone(),
                            format!("{iter_c}.len"),
                            format!("{iter_c}.ptr[_bl_idx]"),
                        ),
                        Ty::Array { elem, len } => {
                            let n = self.eval_const_len(len).unwrap_or(0);
                            (
                                elem.as_ref().clone(),
                                format!("{n}ULL"),
                                format!("{iter_c}.data[_bl_idx]"),
                            )
                        }
                        other => {
                            return Err(format!(
                                "cannot iterate over type '{}' in C11 codegen",
                                other.display()
                            ));
                        }
                    };
                    let ecty = self.ensure_c_type(&elem_ty)?;
                    let ivar = format!("v_{}_{}", mangle_ident(&var.name), ctx.tmp_counter);
                    ctx.tmp_counter += 1;
                    ctx.emit_line(&format!(
                        "for (uint64_t _bl_idx = 0; _bl_idx < {len_expr}; _bl_idx++) {{"
                    ));
                    ctx.indent += 1;
                    ctx.emit_line(&format!("{ecty} {ivar} = {idx_expr};"));
                    ctx.push_scope();
                    ctx.insert_local(
                        var.name.clone(),
                        LocalVar {
                            c_name: ivar,
                            ty: elem_ty,
                            is_ptr: false,
                        },
                    );
                    self.emit_block(ctx, body, None)?;
                    ctx.pop_scope();
                    ctx.indent -= 1;
                    ctx.emit_line("}");
                }
                Ok(())
            }
            Stmt::With { bindings, body, .. } => {
                ctx.push_scope();
                ctx.emit_line("{");
                ctx.indent += 1;
                for wb in bindings {
                    let (ec, et) = self.emit_expr(ctx, &wb.expr, None)?;
                    let cty = self.ensure_c_type(&et)?;
                    let cname = format!("v_{}_{}", mangle_ident(&wb.name.name), ctx.tmp_counter);
                    ctx.tmp_counter += 1;
                    let is_ptr = wb.mode == RetMode::Inout || wb.mode == RetMode::Cap;
                    if is_ptr {
                        ctx.emit_line(&format!("{cty} *{cname} = {ec};"));
                    } else {
                        ctx.emit_line(&format!("{cty} {cname} = {ec};"));
                    }
                    ctx.insert_local(
                        wb.name.name.clone(),
                        LocalVar {
                            c_name: cname,
                            ty: et,
                            is_ptr,
                        },
                    );
                }
                self.emit_block(ctx, body, None)?;
                ctx.indent -= 1;
                ctx.emit_line("}");
                ctx.pop_scope();
                Ok(())
            }
            Stmt::Scope {
                spawns, join_block, ..
            } => {
                // Deterministic sequential execution of structured spawns in native C11!
                ctx.push_scope();
                ctx.emit_line("{");
                ctx.indent += 1;
                for sp in spawns {
                    let callee_expr = path_to_expr_node(&sp.callee);
                    let call = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(callee_expr),
                            args: sp.args.clone(),
                        },
                        span: sp.span,
                    };
                    let (vc, vt) = self.emit_expr(ctx, &call, None)?;
                    if !matches!(vt.unrefine(), Ty::Void) {
                        let cty = self.ensure_c_type(&vt)?;
                        let cname =
                            format!("v_{}_{}", mangle_ident(&sp.name.name), ctx.tmp_counter);
                        ctx.tmp_counter += 1;
                        ctx.emit_line(&format!("{cty} {cname} = {vc};"));
                        ctx.insert_local(
                            sp.name.name.clone(),
                            LocalVar {
                                c_name: cname,
                                ty: vt,
                                is_ptr: false,
                            },
                        );
                    } else {
                        ctx.emit_line(&format!("{vc};"));
                    }
                }
                self.emit_block(ctx, join_block, None)?;
                ctx.indent -= 1;
                ctx.emit_line("}");
                ctx.pop_scope();
                Ok(())
            }
            Stmt::Return(opt_e, _) => {
                let ret_ty = ctx.ret_ty.clone();
                if let Some(e) = opt_e {
                    let expected = match &ret_ty {
                        Ty::ErrorUnion { ok, .. } => ok.as_ref().clone(),
                        other => other.clone(),
                    };
                    let (vc, _) = self.emit_expr(ctx, e, Some(&expected))?;
                    let rtmp = ctx.fresh_tmp("ret");
                    let rcty = self.ensure_c_type(&expected)?;
                    ctx.emit_line(&format!("{rcty} {rtmp} = {vc};"));
                    self.emit_defers(ctx, false)?;
                    match &ret_ty {
                        Ty::ErrorUnion { ok, .. } => {
                            let res_c = self.ensure_c_type(&ret_ty)?;
                            if matches!(ok.unrefine(), Ty::Void) {
                                ctx.emit_line(&format!("return ({res_c}){{ .is_ok = true }};"));
                            } else {
                                ctx.emit_line(&format!(
                                    "return ({res_c}){{ .is_ok = true, .u.ok = {rtmp} }};"
                                ));
                            }
                        }
                        _ => ctx.emit_line(&format!("return {rtmp};")),
                    }
                } else {
                    self.emit_defers(ctx, false)?;
                    match &ret_ty {
                        Ty::ErrorUnion { .. } => {
                            let res_c = self.ensure_c_type(&ret_ty)?;
                            ctx.emit_line(&format!("return ({res_c}){{ .is_ok = true }};"));
                        }
                        _ => ctx.emit_line("return;"),
                    }
                }
                Ok(())
            }
            Stmt::Fail(e, _) => {
                let ret_ty = ctx.ret_ty.clone();
                let err_ty = match &ret_ty {
                    Ty::ErrorUnion { err, .. } => err.as_ref().clone(),
                    _ => return Err("fail statement outside fallible function".into()),
                };
                let (ec, _) = self.emit_expr(ctx, e, Some(&err_ty))?;
                let etmp = ctx.fresh_tmp("err");
                let ecty = self.ensure_c_type(&err_ty)?;
                ctx.emit_line(&format!("{ecty} {etmp} = {ec};"));
                self.emit_defers(ctx, true)?;
                let res_c = self.ensure_c_type(&ret_ty)?;
                if let Ty::ErrorUnion { ok, .. } = &ret_ty {
                    if matches!(ok.unrefine(), Ty::Void) {
                        ctx.emit_line(&format!(
                            "return ({res_c}){{ .is_ok = false, .err = {etmp} }};"
                        ));
                    } else {
                        ctx.emit_line(&format!(
                            "return ({res_c}){{ .is_ok = false, .u.err = {etmp} }};"
                        ));
                    }
                }
                Ok(())
            }
            Stmt::Break(_) => {
                ctx.emit_line("break;");
                Ok(())
            }
            Stmt::Continue(_) => {
                ctx.emit_line("continue;");
                Ok(())
            }
            Stmt::Assert(e, span) => {
                let elided = self.check_or_elide(*span, CheckKind::Assert);
                if !elided {
                    let (ec, _) = self.emit_expr(ctx, e, Some(&Ty::Bool))?;
                    ctx.emit_line(&format!(
                        "if (!({ec})) bl_trap(\"assertion failed\", {});",
                        span.start
                    ));
                }
                Ok(())
            }
            Stmt::Defer { is_err, body, .. } => {
                ctx.defers.push((*is_err, body.clone()));
                Ok(())
            }
        }
    }

    fn emit_match(
        &mut self,
        ctx: &mut FnGenCtx,
        scrutinee: &Expr,
        arms: &[MatchArm],
        dest: Option<(&str, &Ty)>,
    ) -> Result<(), String> {
        let (scr_c, scr_ty) = self.emit_expr(ctx, scrutinee, None)?;
        let scr_cty = self.ensure_c_type(&scr_ty)?;
        let scr_tmp = ctx.fresh_tmp("match");
        ctx.emit_line(&format!("{scr_cty} {scr_tmp} = {scr_c};"));

        for (idx, arm) in arms.iter().enumerate() {
            let cond = self.emit_pat_cond(ctx, &arm.pattern, &scr_tmp, &scr_ty)?;
            let prefix = if idx == 0 { "if" } else { "} else if" };
            if let Some(guard) = &arm.guard {
                // Bind pattern inside nested check if guard is present.
                ctx.emit_line(&format!("{prefix} ({cond}) {{"));
                ctx.indent += 1;
                ctx.push_scope();
                self.emit_pat_binds(ctx, &arm.pattern, &scr_tmp, &scr_ty)?;
                let (gc, _) = self.emit_expr(ctx, guard, Some(&Ty::Bool))?;
                ctx.emit_line(&format!("if ({gc}) {{"));
                ctx.indent += 1;
                self.emit_arm_body(ctx, &arm.body, dest)?;
                ctx.indent -= 1;
                ctx.emit_line("}");
                ctx.pop_scope();
                ctx.indent -= 1;
            } else {
                ctx.emit_line(&format!("{prefix} ({cond}) {{"));
                ctx.indent += 1;
                ctx.push_scope();
                self.emit_pat_binds(ctx, &arm.pattern, &scr_tmp, &scr_ty)?;
                self.emit_arm_body(ctx, &arm.body, dest)?;
                ctx.pop_scope();
                ctx.indent -= 1;
            }
        }
        if !arms.is_empty() {
            ctx.emit_line("} else {");
            ctx.indent += 1;
            ctx.emit_line("bl_trap(\"non-exhaustive match\", 0);");
            ctx.indent -= 1;
            ctx.emit_line("}");
        }
        Ok(())
    }

    fn emit_arm_body(
        &mut self,
        ctx: &mut FnGenCtx,
        body: &ArmBody,
        dest: Option<(&str, &Ty)>,
    ) -> Result<(), String> {
        match body {
            ArmBody::Block(b) => {
                if let Some((d, dt)) = dest {
                    if let Some((v, _)) = self.emit_block(ctx, b, Some(dt))? {
                        ctx.emit_line(&format!("{d} = {v};"));
                    }
                } else {
                    self.emit_block(ctx, b, None)?;
                }
            }
            ArmBody::Expr(e) => {
                if let Some((d, dt)) = dest {
                    let (v, _) = self.emit_expr(ctx, e, Some(dt))?;
                    ctx.emit_line(&format!("{d} = {v};"));
                } else {
                    let (v, _) = self.emit_expr(ctx, e, None)?;
                    if !v.is_empty() {
                        ctx.emit_line(&format!("(void)({v});"));
                    }
                }
            }
            ArmBody::Jump(j) => match j {
                JumpStmt::Return(e, s) => self.emit_stmt(ctx, &Stmt::Return(e.clone(), *s))?,
                JumpStmt::Fail(e, s) => self.emit_stmt(ctx, &Stmt::Fail(e.clone(), *s))?,
                JumpStmt::Break(s) => self.emit_stmt(ctx, &Stmt::Break(*s))?,
                JumpStmt::Continue(s) => self.emit_stmt(ctx, &Stmt::Continue(*s))?,
            },
        }
        Ok(())
    }

    fn emit_pat_cond(
        &mut self,
        ctx: &FnGenCtx,
        pat: &Pattern,
        scr: &str,
        scr_ty: &Ty,
    ) -> Result<String, String> {
        let mut parts = Vec::new();
        for atom in &pat.atoms {
            parts.push(self.emit_pat_atom_cond(ctx, atom, scr, scr_ty)?);
        }
        if parts.is_empty() {
            Ok("true".into())
        } else {
            Ok(parts.join(" || "))
        }
    }

    fn emit_pat_atom_cond(
        &mut self,
        ctx: &FnGenCtx,
        atom: &PatAtom,
        scr: &str,
        scr_ty: &Ty,
    ) -> Result<String, String> {
        match atom {
            PatAtom::Wildcard(_) => Ok("true".into()),
            PatAtom::Lit(lp) => Ok(format!("({scr} == {})", format_lit_pat(lp, scr_ty.unrefine()))),
            PatAtom::Range { lo, hi, .. } => Ok(format!(
                "({scr} >= {} && {scr} <= {})",
                format_lit_pat(lo, scr_ty.unrefine()),
                format_lit_pat(hi, scr_ty.unrefine())
            )),
            PatAtom::DotVariant { name, payload, .. } => {
                match scr_ty.unrefine() {
                    Ty::Option(inner) => {
                        if name.name == "None" {
                            Ok(format!("(!{scr}.is_some)"))
                        } else if name.name == "Some" {
                            if let Some(p) = payload {
                                let sub = self.emit_pat_cond(
                                    ctx,
                                    p,
                                    &format!("{scr}.val"),
                                    inner,
                                )?;
                                Ok(format!("({scr}.is_some && ({sub}))"))
                            } else {
                                Ok(format!("({scr}.is_some)"))
                            }
                        } else {
                            Ok("false".into())
                        }
                    }
                    Ty::ErrorUnion { ok, err } => {
                        if name.name == "Ok" {
                            if let Some(p) = payload {
                                if matches!(ok.unrefine(), Ty::Void) {
                                    Ok(format!("({scr}.is_ok)"))
                                } else {
                                    let sub = self.emit_pat_cond(
                                        ctx,
                                        p,
                                        &format!("{scr}.u.ok"),
                                        ok,
                                    )?;
                                    Ok(format!("({scr}.is_ok && ({sub}))"))
                                }
                            } else {
                                Ok(format!("({scr}.is_ok)"))
                            }
                        } else if name.name == "Err" {
                            if let Some(p) = payload {
                                let field = if matches!(ok.unrefine(), Ty::Void) {
                                    format!("{scr}.err")
                                } else {
                                    format!("{scr}.u.err")
                                };
                                let sub = self.emit_pat_cond(ctx, p, &field, err)?;
                                Ok(format!("(!{scr}.is_ok && ({sub}))"))
                            } else {
                                Ok(format!("(!{scr}.is_ok)"))
                            }
                        } else {
                            Ok("false".into())
                        }
                    }
                    Ty::Enum {
                        name: ename,
                        targs,
                    } => {
                        let einfo = self
                            .pkg
                            .enums
                            .get(ename)
                            .cloned()
                            .ok_or_else(|| format!("unknown enum '{ename}'"))?;
                        let (tm, cm) = build_subst_maps(&einfo.tparams, targs);
                        let cname = self.enum_c_name(&einfo, &tm, &cm);
                        let tag_const = format!("{cname}_TAG_{}", mangle_ident(&name.name));
                        let has_payload = einfo.variants.iter().any(|v| v.payload.is_some());
                        if !has_payload {
                            Ok(format!("({scr} == {tag_const})"))
                        } else if let Some(p) = payload {
                            let vinfo = einfo.variants.iter().find(|v| v.name == name.name);
                            if let Some(Some(pt)) = vinfo.map(|v| &v.payload) {
                                let sub_pt = pt.subst(&tm, &cm);
                                let sub = self.emit_pat_cond(
                                    ctx,
                                    p,
                                    &format!("{scr}.u.v_{}", mangle_ident(&name.name)),
                                    &sub_pt,
                                )?;
                                Ok(format!("({scr}.tag == {tag_const} && ({sub}))"))
                            } else {
                                Ok(format!("({scr}.tag == {tag_const})"))
                            }
                        } else {
                            Ok(format!("({scr}.tag == {tag_const})"))
                        }
                    }
                    _ => Ok("true".into()),
                }
            }
            PatAtom::Path { path, .. } => {
                if path.segments.len() == 1 {
                    let nm = &path.segments[0].name;
                    if let Some(ci) = self.pkg.consts.get(nm) {
                        if let Some(v) = ci.val.as_i128() {
                            return Ok(format!(
                                "({scr} == {})",
                                format_c_int_lit(v, scr_ty.unrefine())
                            ));
                        }
                    }
                    // Otherwise variable binding: always matches!
                    Ok("true".into())
                } else {
                    // Enum.Variant path
                    let vname = &path.segments.last().unwrap().name;
                    self.emit_pat_atom_cond(
                        ctx,
                        &PatAtom::DotVariant {
                            name: Ident {
                                name: vname.clone(),
                                span: path.span,
                            },
                            payload: None,
                            span: path.span,
                        },
                        scr,
                        scr_ty,
                    )
                }
            }
            PatAtom::TupleVariant { path, payload, .. } => {
                let vname = &path.segments.last().unwrap().name;
                self.emit_pat_atom_cond(
                    ctx,
                    &PatAtom::DotVariant {
                        name: Ident {
                            name: vname.clone(),
                            span: path.span,
                        },
                        payload: Some(payload.clone()),
                        span: path.span,
                    },
                    scr,
                    scr_ty,
                )
            }
            PatAtom::Struct { fields, .. } => {
                let mut conds = Vec::new();
                if let Ty::Struct { name, targs, .. } = scr_ty.unrefine() {
                    if let Some(sinfo) = self.pkg.structs.get(name).cloned() {
                        let (tm, cm) = build_subst_maps(&sinfo.tparams, targs);
                        for fp in fields {
                            if let Some(sub_pat) = &fp.pat {
                                if let Some(fd) =
                                    sinfo.fields.iter().find(|f| f.name == fp.name.name)
                                {
                                    let fty = fd.ty.subst(&tm, &cm);
                                    let fexpr = format!("{scr}.f_{}", mangle_ident(&fd.name));
                                    conds.push(self.emit_pat_cond(ctx, sub_pat, &fexpr, &fty)?);
                                }
                            }
                        }
                    }
                }
                if conds.is_empty() {
                    Ok("true".into())
                } else {
                    Ok(conds.join(" && "))
                }
            }
        }
    }

    fn emit_pat_binds_from_expr(
        &mut self,
        ctx: &mut FnGenCtx,
        pat: &Pattern,
        val_expr: &str,
        val_ty: &Ty,
    ) -> Result<(), String> {
        if pat.atoms.len() == 1 {
            match &pat.atoms[0] {
                PatAtom::Wildcard(_) => {
                    if !matches!(val_ty.unrefine(), Ty::Void) {
                        ctx.emit_line(&format!("(void)({val_expr});"));
                    }
                    return Ok(());
                }
                PatAtom::Path { path, .. } if path.segments.len() == 1 => {
                    let name = &path.segments[0].name;
                    let cty = self.ensure_c_type(val_ty)?;
                    let cname = format!("v_{}_{}", mangle_ident(name), ctx.tmp_counter);
                    ctx.tmp_counter += 1;
                    ctx.emit_line(&format!("{cty} {cname} = {val_expr};"));
                    ctx.insert_local(
                        name.clone(),
                        LocalVar {
                            c_name: cname,
                            ty: val_ty.clone(),
                            is_ptr: false,
                        },
                    );
                    return Ok(());
                }
                _ => {}
            }
        }
        let tmp = ctx.fresh_tmp("pat");
        let cty = self.ensure_c_type(val_ty)?;
        ctx.emit_line(&format!("{cty} {tmp} = {val_expr};"));
        self.emit_pat_binds(ctx, pat, &tmp, val_ty)
    }

    fn emit_pat_binds(
        &mut self,
        ctx: &mut FnGenCtx,
        pat: &Pattern,
        scr: &str,
        scr_ty: &Ty,
    ) -> Result<(), String> {
        let Some(atom) = pat.atoms.first() else {
            return Ok(());
        };
        match atom {
            PatAtom::Wildcard(_) | PatAtom::Lit(_) | PatAtom::Range { .. } => Ok(()),
            PatAtom::Path { path, .. } => {
                if path.segments.len() == 1 {
                    let name = &path.segments[0].name;
                    if !self.pkg.consts.contains_key(name) {
                        let cty = self.ensure_c_type(scr_ty)?;
                        let cname = format!("v_{}_{}", mangle_ident(name), ctx.tmp_counter);
                        ctx.tmp_counter += 1;
                        ctx.emit_line(&format!("{cty} {cname} = {scr};"));
                        ctx.insert_local(
                            name.clone(),
                            LocalVar {
                                c_name: cname,
                                ty: scr_ty.clone(),
                                is_ptr: false,
                            },
                        );
                    }
                }
                Ok(())
            }
            PatAtom::DotVariant { name, payload, .. } => {
                if let Some(p) = payload {
                    match scr_ty.unrefine() {
                        Ty::Option(inner) if name.name == "Some" => {
                            self.emit_pat_binds(ctx, p, &format!("{scr}.val"), inner)?;
                        }
                        Ty::ErrorUnion { ok, err } => {
                            if name.name == "Ok" && !matches!(ok.unrefine(), Ty::Void) {
                                self.emit_pat_binds(ctx, p, &format!("{scr}.u.ok"), ok)?;
                            } else if name.name == "Err" {
                                let field = if matches!(ok.unrefine(), Ty::Void) {
                                    format!("{scr}.err")
                                } else {
                                    format!("{scr}.u.err")
                                };
                                self.emit_pat_binds(ctx, p, &field, err)?;
                            }
                        }
                        Ty::Enum {
                            name: ename,
                            targs,
                        } => {
                            if let Some(einfo) = self.pkg.enums.get(ename).cloned() {
                                let (tm, cm) = build_subst_maps(&einfo.tparams, targs);
                                if let Some(Some(pt)) = einfo
                                    .variants
                                    .iter()
                                    .find(|v| v.name == name.name)
                                    .map(|v| &v.payload)
                                {
                                    let sub_pt = pt.subst(&tm, &cm);
                                    self.emit_pat_binds(
                                        ctx,
                                        p,
                                        &format!("{scr}.u.v_{}", mangle_ident(&name.name)),
                                        &sub_pt,
                                    )?;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
            PatAtom::TupleVariant { path, payload, .. } => {
                let vname = path.segments.last().unwrap().clone();
                self.emit_pat_binds(
                    ctx,
                    &Pattern {
                        atoms: vec![PatAtom::DotVariant {
                            name: vname,
                            payload: Some(payload.clone()),
                            span: path.span,
                        }],
                        span: pat.span,
                    },
                    scr,
                    scr_ty,
                )
            }
            PatAtom::Struct { fields, .. } => {
                if let Ty::Struct { name, targs, .. } = scr_ty.unrefine() {
                    if let Some(sinfo) = self.pkg.structs.get(name).cloned() {
                        let (tm, cm) = build_subst_maps(&sinfo.tparams, targs);
                        for fp in fields {
                            if let Some(fd) = sinfo.fields.iter().find(|f| f.name == fp.name.name) {
                                if fd.is_ghost {
                                    continue;
                                }
                                let fty = fd.ty.subst(&tm, &cm);
                                let fexpr = format!("{scr}.f_{}", mangle_ident(&fd.name));
                                if let Some(sub_pat) = &fp.pat {
                                    self.emit_pat_binds(ctx, sub_pat, &fexpr, &fty)?;
                                } else {
                                    let cty = self.ensure_c_type(&fty)?;
                                    let cname = format!(
                                        "v_{}_{}",
                                        mangle_ident(&fp.name.name),
                                        ctx.tmp_counter
                                    );
                                    ctx.tmp_counter += 1;
                                    ctx.emit_line(&format!("{cty} {cname} = {fexpr};"));
                                    ctx.insert_local(
                                        fp.name.name.clone(),
                                        LocalVar {
                                            c_name: cname,
                                            ty: fty,
                                            is_ptr: false,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
                Ok(())
            }
        }
    }

    /// Emit a C lvalue place expression (for assignment targets and `inout` arguments).
    fn emit_place(&mut self, ctx: &mut FnGenCtx, expr: &Expr) -> Result<(String, Ty), String> {
        match &expr.kind {
            ExprKind::Ident(id) => {
                if let Some(lv) = ctx.lookup_local(&id.name).cloned() {
                    let place = if lv.is_ptr {
                        format!("(*{})", lv.c_name)
                    } else {
                        lv.c_name
                    };
                    Ok((place, lv.ty))
                } else {
                    Err(format!("unknown place '{}'", id.name))
                }
            }
            ExprKind::Field { base, field } => {
                let (bc, bty) = self.emit_place(ctx, base)?;
                if let Ty::Struct { name, targs, .. } = bty.unrefine() {
                    let sinfo = self
                        .pkg
                        .structs
                        .get(name)
                        .cloned()
                        .ok_or_else(|| format!("unknown struct '{name}'"))?;
                    let (tm, cm) = build_subst_maps(&sinfo.tparams, targs);
                    let fd = sinfo
                        .fields
                        .iter()
                        .find(|f| f.name == field.name)
                        .ok_or_else(|| format!("unknown field '{}.{}'", name, field.name))?;
                    let fty = self.resolve_ty_in_ctx(&fd.ty.subst(&tm, &cm), ctx);
                    Ok((format!("({bc}.f_{})", mangle_ident(&field.name)), fty))
                } else {
                    Err(format!("field access on non-struct '{}'", bty.display()))
                }
            }
            ExprKind::Bracket { base, args } if args.len() == 1 => {
                let (bc, bty) = self.emit_place(ctx, base)?;
                let IndexArg::Expr(idx_e) = &args[0] else {
                    return Err("range cannot be assignment target".into());
                };
                let (idx_c, _) = self.emit_expr(ctx, idx_e, Some(&Ty::Usize))?;
                let idx_tmp = ctx.fresh_tmp("idx");
                ctx.emit_line(&format!("uint64_t {idx_tmp} = (uint64_t)({idx_c});"));
                let elided = self.check_or_elide(expr.span, CheckKind::Bounds);
                match bty.unrefine() {
                    Ty::Array { elem, len } => {
                        let n = self.eval_const_len(len).unwrap_or(0);
                        if !elided {
                            ctx.emit_line(&format!(
                                "if ({idx_tmp} >= {n}ULL) bl_trap(\"array index out of bounds\", {});",
                                expr.span.start
                            ));
                        }
                        Ok((format!("({bc}.data[{idx_tmp}])"), elem.as_ref().clone()))
                    }
                    Ty::Slice(elem) => {
                        if !elided {
                            ctx.emit_line(&format!(
                                "if ({idx_tmp} >= {bc}.len) bl_trap(\"slice index out of bounds\", {});",
                                expr.span.start
                            ));
                        }
                        Ok((format!("({bc}.ptr[{idx_tmp}])"), elem.as_ref().clone()))
                    }
                    other => Err(format!("cannot index place of type '{}'", other.display())),
                }
            }
            _ => Err("unsupported assignment place".into()),
        }
    }

    fn emit_expr(
        &mut self,
        ctx: &mut FnGenCtx,
        expr: &Expr,
        expected_ty: Option<&Ty>,
    ) -> Result<(String, Ty), String> {
        match &expr.kind {
            ExprKind::Lit(lit) => match lit {
                Literal::Bool(b) => Ok((if *b { "true" } else { "false" }.into(), Ty::Bool)),
                Literal::Int(v, _) => {
                    let ty = expected_ty
                        .map(|t| t.unrefine().clone())
                        .filter(|t| t.is_machine_int())
                        .unwrap_or(Ty::U64);
                    Ok((format_c_int_lit(*v as i128, &ty), ty))
                }
                Literal::Float(f, _) => {
                    let ty = expected_ty
                        .map(|t| t.unrefine().clone())
                        .filter(|t| matches!(t, Ty::F32 | Ty::F64))
                        .unwrap_or(Ty::F64);
                    if ty == Ty::F32 {
                        Ok((format!("bl_canon_f32((float)({f:?}))"), Ty::F32))
                    } else {
                        Ok((format!("bl_canon_f64((double)({f:?}))"), Ty::F64))
                    }
                }
                Literal::Char(c, _) => Ok((format!("(uint32_t){c}U"), Ty::U32)),
                Literal::Str(s, _) => {
                    let escaped = escape_c_string(s.as_bytes());
                    Ok((
                        format!("((bl_str){{ (const uint8_t *)\"{escaped}\", {}ULL }})", s.len()),
                        Ty::Str,
                    ))
                }
                Literal::ByteStr(bytes, _) => {
                    let ty = Ty::Array {
                        elem: Box::new(Ty::U8),
                        len: ConstVal::Int(bytes.len() as i128),
                    };
                    let cty = self.ensure_c_type(&ty)?;
                    let elems: Vec<String> = bytes.iter().map(|b| format!("{b}U")).collect();
                    let body = if elems.is_empty() {
                        "0".into()
                    } else {
                        elems.join(", ")
                    };
                    Ok((format!("(({cty}){{ {{ {body} }} }})"), ty))
                }
            },
            ExprKind::Ident(id) => {
                if let Some(lv) = ctx.lookup_local(&id.name).cloned() {
                    let val = if lv.is_ptr {
                        format!("(*{})", lv.c_name)
                    } else {
                        lv.c_name
                    };
                    return Ok((val, lv.ty));
                }
                if let Some(cv) = ctx.const_map.get(&id.name) {
                    if let Some(v) = cv.as_i128() {
                        let ty = expected_ty
                            .map(|t| t.unrefine().clone())
                            .filter(|t| t.is_machine_int())
                            .unwrap_or(Ty::U32);
                        return Ok((format_c_int_lit(v, &ty), ty));
                    }
                }
                if let Some(ci) = self.pkg.consts.get(&id.name) {
                    return Ok((
                        format!("bl_const_{}", mangle_ident(&ci.name)),
                        ci.ty.clone(),
                    ));
                }
                Err(format!("unresolved identifier '{}' in codegen", id.name))
            }
            ExprKind::DotIdent(id) => {
                let et = expected_ty
                    .map(|t| t.unrefine().clone())
                    .ok_or_else(|| format!("dot-variant '.{}' requires expected type", id.name))?;
                match &et {
                    Ty::Option(inner) if id.name == "None" => {
                        let cty = self.ensure_c_type(&et)?;
                        let _ = inner;
                        Ok((format!("(({cty}){{ .is_some = false }})"), et))
                    }
                    Ty::Enum { name, targs } => {
                        let einfo = self
                            .pkg
                            .enums
                            .get(name)
                            .cloned()
                            .ok_or_else(|| format!("unknown enum '{name}'"))?;
                        let (tm, cm) = build_subst_maps(&einfo.tparams, targs);
                        let cname = self.enum_c_name(&einfo, &tm, &cm);
                        let tag = format!("{cname}_TAG_{}", mangle_ident(&id.name));
                        let has_payload = einfo.variants.iter().any(|v| v.payload.is_some());
                        if !has_payload {
                            Ok((tag, et))
                        } else {
                            Ok((format!("(({cname}){{ .tag = {tag} }})"), et))
                        }
                    }
                    _ => Err(format!("dot-variant '.{}' against unexpected type '{}'", id.name, et.display())),
                }
            }
            ExprKind::Paren(inner) => {
                let (ic, it) = self.emit_expr(ctx, inner, expected_ty)?;
                Ok((format!("({ic})"), it))
            }
            ExprKind::ArrayList(elems) => {
                let elem_expected = expected_ty.and_then(|t| match t.unrefine() {
                    Ty::Array { elem, .. } | Ty::Slice(elem) => Some(elem.as_ref().clone()),
                    _ => None,
                });
                let mut vals = Vec::new();
                let mut elem_ty = elem_expected.clone().unwrap_or(Ty::U64);
                for e in elems {
                    let (vc, vt) = self.emit_expr(ctx, e, elem_expected.as_ref())?;
                    if elem_expected.is_none() && vals.is_empty() {
                        elem_ty = vt;
                    }
                    vals.push(vc);
                }
                let arr_ty = Ty::Array {
                    elem: Box::new(elem_ty),
                    len: ConstVal::Int(elems.len() as i128),
                };
                let cty = self.ensure_c_type(&arr_ty)?;
                let tmp = ctx.fresh_tmp("arr");
                ctx.emit_line(&format!("{cty} {tmp};"));
                for (i, v) in vals.iter().enumerate() {
                    ctx.emit_line(&format!("{tmp}.data[{i}] = {v};"));
                }
                Ok((tmp, arr_ty))
            }
            ExprKind::ArrayRepeat { elem, len } => {
                let elem_expected = expected_ty.and_then(|t| match t.unrefine() {
                    Ty::Array { elem, .. } => Some(elem.as_ref().clone()),
                    _ => None,
                });
                let (ec, et) = self.emit_expr(ctx, elem, elem_expected.as_ref())?;
                let n = self
                    .eval_ast_const_usize(len, ctx)
                    .ok_or_else(|| "array repeat length must be compile-time constant".to_string())?;
                let arr_ty = Ty::Array {
                    elem: Box::new(elem_expected.unwrap_or(et)),
                    len: ConstVal::Int(n as i128),
                };
                let cty = self.ensure_c_type(&arr_ty)?;
                let tmp = ctx.fresh_tmp("rep");
                let etmp = ctx.fresh_tmp("elem");
                let ecty = self.ensure_c_type(match &arr_ty {
                    Ty::Array { elem, .. } => elem,
                    _ => unreachable!(),
                })?;
                ctx.emit_line(&format!("{cty} {tmp};"));
                ctx.emit_line(&format!("{ecty} {etmp} = {ec};"));
                ctx.emit_line(&format!(
                    "for (uint64_t _bl_r = 0; _bl_r < {n}ULL; _bl_r++) {{ {tmp}.data[_bl_r] = {etmp}; }}"
                ));
                Ok((tmp, arr_ty))
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Copy => self.emit_expr(ctx, inner, expected_ty),
                UnaryOp::Not => {
                    let (ic, _) = self.emit_expr(ctx, inner, Some(&Ty::Bool))?;
                    Ok((format!("(!({ic}))"), Ty::Bool))
                }
                UnaryOp::BitNot => {
                    let (ic, it) = self.emit_expr(ctx, inner, expected_ty)?;
                    let cty = self.ensure_c_type(&it)?;
                    Ok((format!("(({cty})(~({ic})))"), it))
                }
                UnaryOp::Neg => {
                    let (ic, it) = self.emit_expr(ctx, inner, expected_ty)?;
                    match it.unrefine() {
                        Ty::F32 => Ok((format!("bl_canon_f32(-({ic}))"), Ty::F32)),
                        Ty::F64 => Ok((format!("bl_canon_f64(-({ic}))"), Ty::F64)),
                        _ => {
                            let elided = self.check_or_elide(expr.span, CheckKind::ArithOverflow);
                            let cty = self.ensure_c_type(&it)?;
                            if elided {
                                Ok((format!("(({cty})(-({ic})))"), it))
                            } else {
                                let helper = checked_neg_helper(it.unrefine());
                                Ok((format!("{helper}({ic}, {})", expr.span.start), it))
                            }
                        }
                    }
                }
                UnaryOp::Try => {
                    let (ic, it) = self.emit_expr(ctx, inner, None)?;
                    let Ty::ErrorUnion { ok, err: src_err } = it.unrefine().clone() else {
                        return Err(format!("`try` on non-error-union '{}'", it.display()));
                    };
                    let res_c = self.ensure_c_type(&it)?;
                    let tmp = ctx.fresh_tmp("try");
                    ctx.emit_line(&format!("{res_c} {tmp} = {ic};"));
                    ctx.emit_line(&format!("if (!{tmp}.is_ok) {{"));
                    ctx.indent += 1;
                    self.emit_defers(ctx, true)?;
                    let fn_ret = ctx.ret_ty.clone();
                    let Ty::ErrorUnion {
                        ok: fn_ok,
                        err: dst_err,
                    } = fn_ret.clone()
                    else {
                        return Err("`try` inside non-fallible function".into());
                    };
                    let src_err_expr = if matches!(ok.unrefine(), Ty::Void) {
                        format!("{tmp}.err")
                    } else {
                        format!("{tmp}.u.err")
                    };
                    let converted_err = self.emit_err_widen(&src_err, &dst_err, &src_err_expr)?;
                    let fn_res_c = self.ensure_c_type(&fn_ret)?;
                    if matches!(fn_ok.unrefine(), Ty::Void) {
                        ctx.emit_line(&format!(
                            "return ({fn_res_c}){{ .is_ok = false, .err = {converted_err} }};"
                        ));
                    } else {
                        ctx.emit_line(&format!(
                            "return ({fn_res_c}){{ .is_ok = false, .u.err = {converted_err} }};"
                        ));
                    }
                    ctx.indent -= 1;
                    ctx.emit_line("}");
                    if matches!(ok.unrefine(), Ty::Void) {
                        Ok((String::new(), Ty::Void))
                    } else {
                        Ok((format!("{tmp}.u.ok"), *ok))
                    }
                }
            },
            ExprKind::Binary { op, left, right } => {
                match op {
                    BinOp::And | BinOp::Or => {
                        let (lc, _) = self.emit_expr(ctx, left, Some(&Ty::Bool))?;
                        let res = ctx.fresh_tmp("log");
                        ctx.emit_line(&format!("bool {res} = {lc};"));
                        if *op == BinOp::And {
                            ctx.emit_line(&format!("if ({res}) {{"));
                        } else {
                            ctx.emit_line(&format!("if (!{res}) {{"));
                        }
                        ctx.indent += 1;
                        let (rc, _) = self.emit_expr(ctx, right, Some(&Ty::Bool))?;
                        ctx.emit_line(&format!("{res} = {rc};"));
                        ctx.indent -= 1;
                        ctx.emit_line("}");
                        Ok((res, Ty::Bool))
                    }
                    BinOp::Imply => {
                        let (lc, _) = self.emit_expr(ctx, left, Some(&Ty::Bool))?;
                        let (rc, _) = self.emit_expr(ctx, right, Some(&Ty::Bool))?;
                        Ok((format!("((!({lc})) || ({rc}))"), Ty::Bool))
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        // Infer numeric hint from whichever side is non-literal.
                        let (lc, lt, rc, _rt) = self.emit_binop_operands(ctx, left, right, None)?;
                        let c_op = op.as_str();
                        let _ = lt;
                        Ok((format!("(({lc}) {c_op} ({rc}))"), Ty::Bool))
                    }
                    _ => {
                        let (lc, lt, rc, _rt) =
                            self.emit_binop_operands(ctx, left, right, expected_ty)?;
                        let res = self.emit_checked_binop(ctx, *op, &lc, &rc, &lt, expr.span)?;
                        Ok((res, lt))
                    }
                }
            }
            ExprKind::Field { base, field } => {
                let (bc, bty) = self.emit_expr(ctx, base, None)?;
                match bty.unrefine() {
                    Ty::Slice(_) | Ty::Str if field.name == "len" => {
                        Ok((format!("({bc}.len)"), Ty::Usize))
                    }
                    Ty::Array { len, .. } if field.name == "len" => {
                        let n = self.eval_const_len(len).unwrap_or(0);
                        Ok((format!("{n}ULL"), Ty::Usize))
                    }
                    Ty::Struct { name, targs, .. } => {
                        let sinfo = self
                            .pkg
                            .structs
                            .get(name)
                            .cloned()
                            .ok_or_else(|| format!("unknown struct '{name}'"))?;
                        let (tm, cm) = build_subst_maps(&sinfo.tparams, targs);
                        let fd = sinfo
                            .fields
                            .iter()
                            .find(|f| f.name == field.name)
                            .ok_or_else(|| format!("unknown field '{}.{}'", name, field.name))?;
                        let fty = self.resolve_ty_in_ctx(&fd.ty.subst(&tm, &cm), ctx);
                        Ok((format!("({bc}.f_{})", mangle_ident(&field.name)), fty))
                    }
                    other => Err(format!(
                        "field '.{}' on unsupported type '{}'",
                        field.name,
                        other.display()
                    )),
                }
            }
            ExprKind::Bracket { base, args } => {
                if args.len() != 1 {
                    return Err("multi-argument bracket expression outside call/struct".into());
                }
                match &args[0] {
                    IndexArg::Expr(idx_e) => {
                        let (bc, bty) = self.emit_expr(ctx, base, None)?;
                        let (ic, _) = self.emit_expr(ctx, idx_e, Some(&Ty::Usize))?;
                        let idx_tmp = ctx.fresh_tmp("idx");
                        ctx.emit_line(&format!("uint64_t {idx_tmp} = (uint64_t)({ic});"));
                        let elided = self.check_or_elide(expr.span, CheckKind::Bounds);
                        match bty.unrefine() {
                            Ty::Array { elem, len } => {
                                let n = self.eval_const_len(len).unwrap_or(0);
                                if !elided {
                                    ctx.emit_line(&format!(
                                        "if ({idx_tmp} >= {n}ULL) bl_trap(\"array index out of bounds\", {});",
                                        expr.span.start
                                    ));
                                }
                                Ok((format!("({bc}.data[{idx_tmp}])"), elem.as_ref().clone()))
                            }
                            Ty::Slice(elem) => {
                                if !elided {
                                    ctx.emit_line(&format!(
                                        "if ({idx_tmp} >= {bc}.len) bl_trap(\"slice index out of bounds\", {});",
                                        expr.span.start
                                    ));
                                }
                                Ok((format!("({bc}.ptr[{idx_tmp}])"), elem.as_ref().clone()))
                            }
                            Ty::Str => {
                                if !elided {
                                    ctx.emit_line(&format!(
                                        "if ({idx_tmp} >= {bc}.len) bl_trap(\"str index out of bounds\", {});",
                                        expr.span.start
                                    ));
                                }
                                Ok((format!("({bc}.ptr[{idx_tmp}])"), Ty::U8))
                            }
                            other => {
                                Err(format!("cannot index type '{}'", other.display()))
                            }
                        }
                    }
                    IndexArg::Range {
                        lo, hi, inclusive, ..
                    } => {
                        // Sub-slicing `arr[lo..hi]` or `s[lo..hi]`!
                        let (base_place, bty) = match self.emit_place(ctx, base) {
                            Ok(p) => p,
                            Err(_) => {
                                let (bc, bt) = self.emit_expr(ctx, base, None)?;
                                let btmp = ctx.fresh_tmp("sbase");
                                let bcty = self.ensure_c_type(&bt)?;
                                ctx.emit_line(&format!("{bcty} {btmp} = {bc};"));
                                (btmp, bt)
                            }
                        };
                        let (elem_ty, ptr_expr, len_expr) = match bty.unrefine() {
                            Ty::Array { elem, len } => {
                                let n = self.eval_const_len(len).unwrap_or(0);
                                (
                                    elem.as_ref().clone(),
                                    format!("(&{base_place}.data[0])"),
                                    format!("{n}ULL"),
                                )
                            }
                            Ty::Slice(elem) => (
                                elem.as_ref().clone(),
                                format!("{base_place}.ptr"),
                                format!("{base_place}.len"),
                            ),
                            other => {
                                return Err(format!("cannot slice type '{}'", other.display()));
                            }
                        };
                        let lo_c = if let Some(le) = lo {
                            let (c, _) = self.emit_expr(ctx, le, Some(&Ty::Usize))?;
                            format!("(uint64_t)({c})")
                        } else {
                            "0ULL".into()
                        };
                        let hi_c = if let Some(he) = hi {
                            let (c, _) = self.emit_expr(ctx, he, Some(&Ty::Usize))?;
                            if *inclusive {
                                format!("((uint64_t)({c}) + 1ULL)")
                            } else {
                                format!("(uint64_t)({c})")
                            }
                        } else {
                            len_expr.clone()
                        };
                        let lo_t = ctx.fresh_tmp("slo");
                        let hi_t = ctx.fresh_tmp("shi");
                        ctx.emit_line(&format!("uint64_t {lo_t} = {lo_c};"));
                        ctx.emit_line(&format!("uint64_t {hi_t} = {hi_c};"));
                        let elided = self.check_or_elide(expr.span, CheckKind::Bounds);
                        if !elided {
                            ctx.emit_line(&format!(
                                "if ({lo_t} > {hi_t} || {hi_t} > {len_expr}) bl_trap(\"slice bounds out of range\", {});",
                                expr.span.start
                            ));
                        }
                        let slice_ty = Ty::Slice(Box::new(elem_ty));
                        let scty = self.ensure_c_type(&slice_ty)?;
                        Ok((
                            format!(
                                "(({scty}){{ .ptr = ({ptr_expr}) + {lo_t}, .len = {hi_t} - {lo_t} }})"
                            ),
                            slice_ty,
                        ))
                    }
                }
            }
            ExprKind::StructLit { head, fields } => {
                let (ty_name, bargs) = match &head.kind {
                    ExprKind::Ident(id) => (id.name.clone(), None),
                    ExprKind::Bracket { base, args } => {
                        if let ExprKind::Ident(id) = &base.kind {
                            (id.name.clone(), Some(args.as_slice()))
                        } else {
                            return Err("unsupported struct literal head".into());
                        }
                    }
                    _ => return Err("unsupported struct literal head".into()),
                };
                let (sinfo, tm, cm, sty) = if ty_name == "Self" {
                    let st = ctx
                        .self_ty
                        .clone()
                        .ok_or_else(|| "Self outside impl block".to_string())?;
                    let Ty::Struct {
                        name: sn,
                        targs,
                        ..
                    } = &st
                    else {
                        return Err("Self is not a struct".into());
                    };
                    let si = self.pkg.structs.get(sn).cloned().unwrap();
                    let (tm, cm) = build_subst_maps(&si.tparams, targs);
                    (si, tm, cm, st)
                } else {
                    let si = self
                        .pkg
                        .structs
                        .get(&ty_name)
                        .cloned()
                        .ok_or_else(|| format!("unknown struct '{ty_name}'"))?;
                    let targs = if let Some(ba) = bargs {
                        self.resolve_bracket_targs(&si.tparams, ba, ctx)
                    } else if let Some(Ty::Struct {
                        name: en,
                        targs: eta,
                        ..
                    }) = expected_ty.map(|t| t.unrefine())
                    {
                        if en == &ty_name {
                            eta.clone()
                        } else {
                            vec![]
                        }
                    } else {
                        vec![]
                    };
                    let (tm, cm) = build_subst_maps(&si.tparams, &targs);
                    let sty = Ty::Struct {
                        name: si.name.clone(),
                        targs,
                        kind: si.kind,
                    };
                    (si, tm, cm, sty)
                };
                let cty = self.ensure_c_type(&sty)?;
                let tmp = ctx.fresh_tmp("st");
                ctx.emit_line(&format!("{cty} {tmp} = {{0}};"));
                for fi in fields {
                    if let Some(fd) = sinfo.fields.iter().find(|f| f.name == fi.name.name) {
                        if fd.is_ghost {
                            continue;
                        }
                        let fty = self.resolve_ty_in_ctx(&fd.ty.subst(&tm, &cm), ctx);
                        let val_expr = fi.value.clone().unwrap_or(Expr {
                            kind: ExprKind::Ident(fi.name.clone()),
                            span: fi.span,
                        });
                        let (vc, _) = self.emit_expr(ctx, &val_expr, Some(&fty))?;
                        ctx.emit_line(&format!("{tmp}.f_{} = {vc};", mangle_ident(&fd.name)));
                    }
                }
                Ok((tmp, sty))
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                // Determine result type from expected_ty or by peeking then_block!
                let (cond_c, _) = self.emit_expr(ctx, cond, Some(&Ty::Bool))?;
                let res_ty = expected_ty
                    .cloned()
                    .unwrap_or_else(|| self.infer_block_ty(ctx, then_block));
                if matches!(res_ty.unrefine(), Ty::Void | Ty::Never) {
                    ctx.emit_line(&format!("if ({cond_c}) {{"));
                    ctx.indent += 1;
                    self.emit_block(ctx, then_block, None)?;
                    ctx.indent -= 1;
                    ctx.emit_line("} else {");
                    ctx.indent += 1;
                    match else_branch.as_ref() {
                        ElseBranch::Block(b) => {
                            self.emit_block(ctx, b, None)?;
                        }
                        ElseBranch::If(e) => {
                            let (ec, _) = self.emit_expr(ctx, e, None)?;
                            if !ec.is_empty() {
                                ctx.emit_line(&format!("(void)({ec});"));
                            }
                        }
                    }
                    ctx.indent -= 1;
                    ctx.emit_line("}");
                    Ok((String::new(), Ty::Void))
                } else {
                    let cty = self.ensure_c_type(&res_ty)?;
                    let tmp = ctx.fresh_tmp("if");
                    ctx.emit_line(&format!("{cty} {tmp};"));
                    ctx.emit_line(&format!("if ({cond_c}) {{"));
                    ctx.indent += 1;
                    if let Some((v, _)) = self.emit_block(ctx, then_block, Some(&res_ty))? {
                        ctx.emit_line(&format!("{tmp} = {v};"));
                    }
                    ctx.indent -= 1;
                    ctx.emit_line("} else {");
                    ctx.indent += 1;
                    match else_branch.as_ref() {
                        ElseBranch::Block(b) => {
                            if let Some((v, _)) = self.emit_block(ctx, b, Some(&res_ty))? {
                                ctx.emit_line(&format!("{tmp} = {v};"));
                            }
                        }
                        ElseBranch::If(e) => {
                            let (v, _) = self.emit_expr(ctx, e, Some(&res_ty))?;
                            ctx.emit_line(&format!("{tmp} = {v};"));
                        }
                    }
                    ctx.indent -= 1;
                    ctx.emit_line("}");
                    Ok((tmp, res_ty))
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                let res_ty = expected_ty
                    .cloned()
                    .unwrap_or_else(|| self.infer_match_ty(ctx, arms));
                if matches!(res_ty.unrefine(), Ty::Void | Ty::Never) {
                    self.emit_match(ctx, scrutinee, arms, None)?;
                    Ok((String::new(), Ty::Void))
                } else {
                    let cty = self.ensure_c_type(&res_ty)?;
                    let tmp = ctx.fresh_tmp("m");
                    ctx.emit_line(&format!("{cty} {tmp};"));
                    self.emit_match(ctx, scrutinee, arms, Some((&tmp, &res_ty)))?;
                    Ok((tmp, res_ty))
                }
            }
            ExprKind::AtCall { func, args } => self.emit_at_call(ctx, *func, args, expected_ty),
            ExprKind::Call { callee, args } => self.emit_call(ctx, callee, args, expected_ty, expr.span),
            ExprKind::Quant { .. } | ExprKind::Reduce { .. } => {
                // Spec-only expression; unreachable in executable code.
                Ok(("true".into(), Ty::Bool))
            }
        }
    }

    fn emit_at_call(
        &mut self,
        ctx: &mut FnGenCtx,
        func: AtFn,
        args: &[Arg],
        expected_ty: Option<&Ty>,
    ) -> Result<(String, Ty), String> {
        match func {
            AtFn::WrapAdd | AtFn::WrapSub | AtFn::WrapMul | AtFn::WrapShl => {
                let (ac, at) = self.emit_expr(ctx, &args[0].expr, expected_ty)?;
                let (bc, _) = self.emit_expr(ctx, &args[1].expr, Some(&at))?;
                let cty = self.ensure_c_type(&at)?;
                let uty = unsigned_c_type(at.unrefine());
                let res = match func {
                    AtFn::WrapAdd => format!("(({cty})(({uty})({ac}) + ({uty})({bc})))"),
                    AtFn::WrapSub => format!("(({cty})(({uty})({ac}) - ({uty})({bc})))"),
                    AtFn::WrapMul => format!("(({cty})(({uty})({ac}) * ({uty})({bc})))"),
                    AtFn::WrapShl => {
                        let bits = at.bit_width().unwrap_or(64);
                        format!("(({cty})(({uty})({ac}) << (({bc}) & {}U)))", bits - 1)
                    }
                    _ => unreachable!(),
                };
                Ok((res, at))
            }
            AtFn::SatAdd | AtFn::SatSub | AtFn::SatMul => {
                let (ac, at) = self.emit_expr(ctx, &args[0].expr, expected_ty)?;
                let (bc, _) = self.emit_expr(ctx, &args[1].expr, Some(&at))?;
                let helper = sat_helper(func, at.unrefine());
                Ok((format!("{helper}({ac}, {bc})"), at))
            }
            AtFn::SizeOf => {
                let ty = self.expr_as_ty(&args[0].expr, ctx);
                let sz = self.pkg.layout_of(&ty).map(|(s, _)| s).unwrap_or(8);
                Ok((format!("{sz}ULL"), Ty::Usize))
            }
            AtFn::AlignOf => {
                let ty = self.expr_as_ty(&args[0].expr, ctx);
                let al = self.pkg.layout_of(&ty).map(|(_, a)| a).unwrap_or(8);
                Ok((format!("{al}ULL"), Ty::Usize))
            }
            AtFn::Bitcast => {
                let dst_ty = self.expr_as_ty(&args[0].expr, ctx);
                let (vc, _) = self.emit_expr(ctx, &args[1].expr, None)?;
                let dst_c = self.ensure_c_type(&dst_ty)?;
                let tmp = ctx.fresh_tmp("bc");
                let src_tmp = ctx.fresh_tmp("bcsrc");
                ctx.emit_line(&format!("__typeof__({vc}) {src_tmp} = {vc};"));
                ctx.emit_line(&format!("{dst_c} {tmp};"));
                ctx.emit_line(&format!("memcpy(&{tmp}, &{src_tmp}, sizeof({tmp}));"));
                Ok((tmp, dst_ty))
            }
        }
    }

    fn emit_call(
        &mut self,
        ctx: &mut FnGenCtx,
        callee: &Expr,
        args: &[Arg],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> Result<(String, Ty), String> {
        // 1. Method call or associated call `base.method(args)`!
        if let ExprKind::Field { base, field } = &callee.kind {
            // 1a. `.expect("why")` on `?T` or `T ! E`!
            if field.name == "expect" {
                let (bc, bty) = self.emit_expr(ctx, base, None)?;
                let msg = args
                    .first()
                    .and_then(|a| match &a.expr.kind {
                        ExprKind::Lit(Literal::Str(s, _)) => Some(s.as_str()),
                        _ => None,
                    })
                    .unwrap_or("expect failed");
                let elided = self.check_or_elide(span, CheckKind::Expect);
                let tmp = ctx.fresh_tmp("exp");
                let bcty = self.ensure_c_type(&bty)?;
                ctx.emit_line(&format!("{bcty} {tmp} = {bc};"));
                match bty.unrefine() {
                    Ty::Option(inner) => {
                        if !elided {
                            ctx.emit_line(&format!(
                                "if (!{tmp}.is_some) bl_trap(\"{}\", {});",
                                escape_c_string(msg.as_bytes()),
                                span.start
                            ));
                        }
                        if matches!(inner.unrefine(), Ty::Void) {
                            return Ok((String::new(), Ty::Void));
                        }
                        return Ok((format!("{tmp}.val"), inner.as_ref().clone()));
                    }
                    Ty::ErrorUnion { ok, .. } => {
                        if !elided {
                            ctx.emit_line(&format!(
                                "if (!{tmp}.is_ok) bl_trap(\"{}\", {});",
                                escape_c_string(msg.as_bytes()),
                                span.start
                            ));
                        }
                        if matches!(ok.unrefine(), Ty::Void) {
                            return Ok((String::new(), Ty::Void));
                        }
                        return Ok((format!("{tmp}.u.ok"), ok.as_ref().clone()));
                    }
                    _ => return Err(format!(".expect() on unsupported type '{}'", bty.display())),
                }
            }

            // 1b. Primitive `.exact(x)` checked cast!
            if field.name == "exact" {
                if let ExprKind::Ident(id) = &base.kind {
                    if let Some(dst_ty) = prim_ty_by_name(&id.name) {
                        let (ac, at) = self.emit_expr(ctx, &args[0].expr, None)?;
                        let elided = self.check_or_elide(span, CheckKind::ExactCast);
                        let dst_c = self.ensure_c_type(&dst_ty)?;
                        if elided {
                            return Ok((format!("(({dst_c})({ac}))"), dst_ty));
                        }
                        let tmp = ctx.fresh_tmp("ex");
                        let src_c = self.ensure_c_type(&at)?;
                        ctx.emit_line(&format!("{src_c} {tmp} = {ac};"));
                        if let Some((lo, hi)) = dst_ty.int_bounds() {
                            if at.is_signed() && dst_ty.is_unsigned() {
                                ctx.emit_line(&format!(
                                    "if ({tmp} < 0 || (uint64_t){tmp} > {}ULL) bl_trap(\"exact cast out of range\", {});",
                                    hi as u64, span.start
                                ));
                            } else if at.is_unsigned() && dst_ty.is_unsigned() {
                                if (hi as u128) < u64::MAX as u128 {
                                    ctx.emit_line(&format!(
                                        "if ((uint64_t){tmp} > {}ULL) bl_trap(\"exact cast out of range\", {});",
                                        hi as u64, span.start
                                    ));
                                }
                            } else if at.is_unsigned() && dst_ty.is_signed() {
                                ctx.emit_line(&format!(
                                    "if ((uint64_t){tmp} > {}ULL) bl_trap(\"exact cast out of range\", {});",
                                    hi as u64, span.start
                                ));
                            } else {
                                ctx.emit_line(&format!(
                                    "if ((int64_t){tmp} < {}LL || (int64_t){tmp} > {}LL) bl_trap(\"exact cast out of range\", {});",
                                    lo as i64, hi as i64, span.start
                                ));
                            }
                        }
                        return Ok((format!("(({dst_c}){tmp})"), dst_ty));
                    }
                }
            }

            // 1c. Refinement `R.check(x)` -> `?R`!
            if field.name == "check" {
                if let ExprKind::Ident(id) = &base.kind {
                    if let Some(tinfo) = self.pkg.types.get(&id.name).cloned() {
                        let (ac, _) = self.emit_expr(ctx, &args[0].expr, Some(&tinfo.base_ty))?;
                        let rty = Ty::Refinement {
                            name: tinfo.name.clone(),
                            base: Box::new(tinfo.base_ty.clone()),
                            targs: vec![],
                        };
                        let opt_ty = Ty::Option(Box::new(rty));
                        let opt_c = self.ensure_c_type(&opt_ty)?;
                        let base_c = self.ensure_c_type(&tinfo.base_ty)?;
                        let vtmp = ctx.fresh_tmp("chk");
                        ctx.emit_line(&format!("{base_c} {vtmp} = {ac};"));
                        if let Some(pred) = &tinfo.refinement {
                            ctx.push_scope();
                            ctx.insert_local(
                                "self".into(),
                                LocalVar {
                                    c_name: vtmp.clone(),
                                    ty: tinfo.base_ty.clone(),
                                    is_ptr: false,
                                },
                            );
                            let (pc, _) = self.emit_expr(ctx, pred, Some(&Ty::Bool))?;
                            ctx.pop_scope();
                            let otmp = ctx.fresh_tmp("opt");
                            ctx.emit_line(&format!(
                                "{opt_c} {otmp} = ({pc}) ? ({opt_c}){{ .is_some = true, .val = {vtmp} }} : ({opt_c}){{ .is_some = false }};"
                            ));
                            return Ok((otmp, opt_ty));
                        }
                        return Ok((
                            format!("(({opt_c}){{ .is_some = true, .val = {vtmp} }})"),
                            opt_ty,
                        ));
                    }
                }
            }

            // 1d. Associated static method call `Type[args].method(...)` or `Type.method(...)`!
            if let Some((type_name, bargs)) = self.as_type_head(base) {
                let sname = if type_name == "Self" {
                    match &ctx.self_ty {
                        Some(Ty::Struct { name, .. }) => name.clone(),
                        _ => type_name,
                    }
                } else {
                    type_name
                };
                let fn_key = format!("{sname}.{}", field.name);
                if let Some(finfo) = self.pkg.lookup_fn(&fn_key).cloned() {
                    let sinfo = self.pkg.structs.get(&sname).cloned();
                    let targs = if let (Some(si), Some(ba)) = (&sinfo, bargs) {
                        self.resolve_bracket_targs(&si.tparams, ba, ctx)
                    } else {
                        vec![]
                    };
                    let (tm, cm) = sinfo
                        .as_ref()
                        .map(|si| build_subst_maps(&si.tparams, &targs))
                        .unwrap_or_default();
                    let owner_ty = sinfo.map(|si| Ty::Struct {
                        name: si.name,
                        targs,
                        kind: si.kind,
                    });
                    return self.emit_resolved_call(ctx, &finfo, None, args, tm, cm, owner_ty);
                }
            }

            // 1e. Receiver method call `recv.method(args)` (including `cap` methods)!
            let (recv_place, recv_ty) = match self.emit_place(ctx, base) {
                Ok(p) => (Some(p.0), p.1),
                Err(_) => {
                    let (rc, rt) = self.emit_expr(ctx, base, None)?;
                    let rtmp = ctx.fresh_tmp("recv");
                    let rcty = self.ensure_c_type(&rt)?;
                    ctx.emit_line(&format!("{rcty} {rtmp} = {rc};"));
                    (Some(rtmp), rt)
                }
            };
            let recv_str = recv_place.unwrap();
            match recv_ty.unrefine() {
                Ty::Cap { name } => {
                    // Cap methods are host-provided; emit deterministic default stub in pure C11 library builds.
                    if let Some(cinfo) = self.pkg.caps.get(name) {
                        if let Some(m) = cinfo.methods.iter().find(|m| m.name == field.name) {
                            // Evaluate arguments for side effects.
                            for a in args {
                                let (ac, _) = self.emit_expr(ctx, &a.expr, None)?;
                                if !ac.is_empty() {
                                    ctx.emit_line(&format!("(void)({ac});"));
                                }
                            }
                            return Ok((default_c_value(&m.ret.ty), m.ret.ty.clone()));
                        }
                    }
                    return Ok(("true".into(), Ty::Bool));
                }
                Ty::Struct { name, targs, .. } => {
                    let fn_key = format!("{name}.{}", field.name);
                    if let Some(finfo) = self.pkg.lookup_fn(&fn_key).cloned() {
                        let sinfo = self.pkg.structs.get(name).cloned().unwrap();
                        let (tm, cm) = build_subst_maps(&sinfo.tparams, targs);
                        return self.emit_resolved_call(
                            ctx,
                            &finfo,
                            Some((recv_str, recv_ty.clone())),
                            args,
                            tm,
                            cm,
                            Some(recv_ty.clone()),
                        );
                    }
                }
                _ => {}
            }
        }

        // 2. `.Some(v)` / `.Variant(v)` constructor call!
        if let ExprKind::DotIdent(id) = &callee.kind {
            let et = expected_ty
                .map(|t| t.unrefine().clone())
                .ok_or_else(|| format!("constructor '.{}(..)' requires expected type", id.name))?;
            match &et {
                Ty::Option(inner) if id.name == "Some" => {
                    let (ac, _) = self.emit_expr(ctx, &args[0].expr, Some(inner))?;
                    let cty = self.ensure_c_type(&et)?;
                    return Ok((format!("(({cty}){{ .is_some = true, .val = {ac} }})"), et));
                }
                Ty::Enum { name, targs } => {
                    let einfo = self.pkg.enums.get(name).cloned().unwrap();
                    let (tm, cm) = build_subst_maps(&einfo.tparams, targs);
                    let cname = self.enum_c_name(&einfo, &tm, &cm);
                    let tag = format!("{cname}_TAG_{}", mangle_ident(&id.name));
                    let pty = einfo
                        .variants
                        .iter()
                        .find(|v| v.name == id.name)
                        .and_then(|v| v.payload.clone())
                        .map(|t| t.subst(&tm, &cm));
                    let (ac, _) = self.emit_expr(ctx, &args[0].expr, pty.as_ref())?;
                    return Ok((
                        format!(
                            "(({cname}){{ .tag = {tag}, .u.v_{} = {ac} }})",
                            mangle_ident(&id.name)
                        ),
                        et,
                    ));
                }
                _ => {}
            }
        }

        // 3. Direct function call `f(args)`, generic call `f[T, N](args)`, primitive cast `usize(x)`, or refinement `R(x)`!
        let (fn_name, bargs) = match &callee.kind {
            ExprKind::Ident(id) => (id.name.clone(), None),
            ExprKind::Bracket { base, args: ba } => {
                if let ExprKind::Ident(id) = &base.kind {
                    (id.name.clone(), Some(ba.as_slice()))
                } else {
                    return Err("unsupported generic callee".into());
                }
            }
            _ => return Err("unsupported call expression".into()),
        };

        // 3a. Primitive conversion `u8(x)`, `usize(x)`, etc.
        if let Some(dst_ty) = prim_ty_by_name(&fn_name) {
            let (ac, _) = self.emit_expr(ctx, &args[0].expr, None)?;
            let dst_c = self.ensure_c_type(&dst_ty)?;
            if dst_ty == Ty::F32 {
                return Ok((format!("bl_canon_f32((float)({ac}))"), Ty::F32));
            }
            if dst_ty == Ty::F64 {
                return Ok((format!("bl_canon_f64((double)({ac}))"), Ty::F64));
            }
            return Ok((format!("(({dst_c})({ac}))"), dst_ty));
        }

        // 3b. Nominal refinement constructor `R(x)`!
        if let Some(tinfo) = self.pkg.types.get(&fn_name).cloned() {
            let (ac, _) = self.emit_expr(ctx, &args[0].expr, Some(&tinfo.base_ty))?;
            let rty = Ty::Refinement {
                name: tinfo.name.clone(),
                base: Box::new(tinfo.base_ty.clone()),
                targs: vec![],
            };
            let base_c = self.ensure_c_type(&tinfo.base_ty)?;
            let vtmp = ctx.fresh_tmp("ref");
            ctx.emit_line(&format!("{base_c} {vtmp} = {ac};"));
            if let Some(pred) = &tinfo.refinement {
                let elided = self.check_or_elide(span, CheckKind::Assert);
                if !elided {
                    ctx.push_scope();
                    ctx.insert_local(
                        "self".into(),
                        LocalVar {
                            c_name: vtmp.clone(),
                            ty: tinfo.base_ty.clone(),
                            is_ptr: false,
                        },
                    );
                    let (pc, _) = self.emit_expr(ctx, pred, Some(&Ty::Bool))?;
                    ctx.pop_scope();
                    ctx.emit_line(&format!(
                        "if (!({pc})) bl_trap(\"refinement predicate failed\", {});",
                        span.start
                    ));
                }
            }
            return Ok((vtmp, rty));
        }

        // 3c. Named function call!
        if let Some(finfo) = self.pkg.lookup_fn(&fn_name).cloned() {
            let targs = if let Some(ba) = bargs {
                self.resolve_bracket_targs(&finfo.tparams, ba, ctx)
            } else {
                vec![]
            };
            let (tm, cm) = build_subst_maps(&finfo.tparams, &targs);
            return self.emit_resolved_call(ctx, &finfo, None, args, tm, cm, None);
        }

        Err(format!("unresolved callee '{fn_name}' in C11 codegen"))
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_resolved_call(
        &mut self,
        ctx: &mut FnGenCtx,
        callee: &FnInfo,
        recv: Option<(String, Ty)>,
        args: &[Arg],
        mut tm: BTreeMap<String, Ty>,
        mut cm: BTreeMap<String, ConstVal>,
        owner_ty: Option<Ty>,
    ) -> Result<(String, Ty), String> {
        let mut c_args = Vec::new();
        let mut param_idx = 0usize;

        if let Some((rplace, _rty)) = recv {
            if let Some(p0) = callee.params.first() {
                if p0.mode == Mode::Inout || p0.mode == Mode::Cap {
                    c_args.push(format!("(&({rplace}))"));
                } else {
                    c_args.push(rplace);
                }
                param_idx = 1;
            }
        }

        for (p, a) in callee.params[param_idx..].iter().zip(args.iter()) {
            let pty = p.ty.subst(&tm, &cm);
            if p.mode == Mode::Inout || p.mode == Mode::Cap {
                let (place, aty) = self.emit_place(ctx, &a.expr)?;
                infer_type_params(&p.ty, &aty, &mut tm, &mut cm);
                c_args.push(format!("(&({place}))"));
            } else {
                let expected = if matches!(pty, Ty::TypeParam(_)) {
                    None
                } else {
                    Some(pty)
                };
                let (ac, aty) = self.emit_expr(ctx, &a.expr, expected.as_ref())?;
                infer_type_params(&p.ty, &aty, &mut tm, &mut cm);
                c_args.push(ac);
            }
        }

        let cname = self.enqueue_fn(&callee.key, tm.clone(), cm.clone(), owner_ty.clone());
        let mut ret_ty = callee.ret.ty.subst(&tm, &cm);
        if let Ty::Struct { name, .. } = &ret_ty {
            if name == "Self" {
                if let Some(ot) = owner_ty {
                    ret_ty = ot;
                }
            }
        }
        let call_expr = format!("{cname}({})", c_args.join(", "));
        if matches!(ret_ty.unrefine(), Ty::Void) {
            Ok((call_expr, Ty::Void))
        } else {
            let tmp = ctx.fresh_tmp("call");
            let rcty = self.ensure_c_type(&ret_ty)?;
            ctx.emit_line(&format!("{rcty} {tmp} = {call_expr};"));
            Ok((tmp, ret_ty))
        }
    }

    fn emit_err_widen(
        &mut self,
        src_err: &Ty,
        dst_err: &Ty,
        src_expr: &str,
    ) -> Result<String, String> {
        if src_err == dst_err {
            return Ok(src_expr.to_string());
        }
        if let (
            Ty::Enum {
                name: sn,
                targs: st,
            },
            Ty::Enum {
                name: dn,
                targs: dt,
            },
        ) = (src_err.unrefine(), dst_err.unrefine())
        {
            let se = self.pkg.enums.get(sn).cloned().unwrap();
            let de = self.pkg.enums.get(dn).cloned().unwrap();
            let (stm, scm) = build_subst_maps(&se.tparams, st);
            let (dtm, dcm) = build_subst_maps(&de.tparams, dt);
            let sc = self.enum_c_name(&se, &stm, &scm);
            let dc = self.enum_c_name(&de, &dtm, &dcm);
            let src_has_p = se.variants.iter().any(|v| v.payload.is_some());
            let dst_has_p = de.variants.iter().any(|v| v.payload.is_some());
            if !src_has_p && !dst_has_p {
                // Build inline ternary mapping matching tag names!
                let mut expr = format!("{dc}_TAG_{}", mangle_ident(&de.variants[0].name));
                for sv in se.variants.iter().rev() {
                    if de.variants.iter().any(|dv| dv.name == sv.name) {
                        let s_tag = format!("{sc}_TAG_{}", mangle_ident(&sv.name));
                        let d_tag = format!("{dc}_TAG_{}", mangle_ident(&sv.name));
                        expr = format!("(({src_expr}) == {s_tag} ? {d_tag} : {expr})");
                    }
                }
                return Ok(expr);
            }
        }
        Ok(src_expr.to_string())
    }

    fn emit_binop_operands(
        &mut self,
        ctx: &mut FnGenCtx,
        left: &Expr,
        right: &Expr,
        expected_ty: Option<&Ty>,
    ) -> Result<(String, Ty, String, Ty), String> {
        let left_is_lit = matches!(left.kind, ExprKind::Lit(Literal::Int(..)));
        let right_is_lit = matches!(right.kind, ExprKind::Lit(Literal::Int(..)));
        if left_is_lit && !right_is_lit {
            let (rc, rt) = self.emit_expr(ctx, right, expected_ty)?;
            let (lc, lt) = self.emit_expr(ctx, left, Some(&rt))?;
            Ok((lc, lt, rc, rt))
        } else {
            let (lc, lt) = self.emit_expr(ctx, left, expected_ty)?;
            let hint = if lt.is_machine_int() || lt.is_float() {
                Some(&lt)
            } else {
                expected_ty
            };
            let (rc, rt) = self.emit_expr(ctx, right, hint)?;
            Ok((lc, lt, rc, rt))
        }
    }

    fn emit_checked_binop(
        &mut self,
        ctx: &mut FnGenCtx,
        op: BinOp,
        lc: &str,
        rc: &str,
        ty: &Ty,
        span: Span,
    ) -> Result<String, String> {
        let base = ty.unrefine();
        if base.is_float() {
            let canon = if *base == Ty::F32 {
                "bl_canon_f32"
            } else {
                "bl_canon_f64"
            };
            return Ok(format!("{canon}(({lc}) {} ({rc}))", op.as_str()));
        }
        let cty = self.ensure_c_type(base)?;
        match op {
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                Ok(format!("(({cty})(({lc}) {} ({rc})))", op.as_str()))
            }
            BinOp::Shl | BinOp::Shr => {
                let elided = self.check_or_elide(span, CheckKind::ShiftRange);
                let bits = base.bit_width().unwrap_or(64);
                if elided {
                    Ok(format!("(({cty})(({lc}) {} ({rc})))", op.as_str()))
                } else {
                    let rt = ctx.fresh_tmp("sh");
                    ctx.emit_line(&format!("uint64_t {rt} = (uint64_t)({rc});"));
                    ctx.emit_line(&format!(
                        "if ({rt} >= {bits}ULL) bl_trap(\"shift out of range\", {});",
                        span.start
                    ));
                    Ok(format!("(({cty})(({lc}) {} {rt}))", op.as_str()))
                }
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let elided = self.check_or_elide(span, CheckKind::ArithOverflow);
                if elided {
                    Ok(format!("(({cty})(({lc}) {} ({rc})))", op.as_str()))
                } else {
                    let helper = checked_arith_helper(op, base);
                    Ok(format!("{helper}({lc}, {rc}, {})", span.start))
                }
            }
            BinOp::Div | BinOp::Rem => {
                let elided = self.check_or_elide(span, CheckKind::DivZero);
                if elided {
                    Ok(format!("(({cty})(({lc}) {} ({rc})))", op.as_str()))
                } else {
                    let helper = checked_div_helper(op, base);
                    Ok(format!("{helper}({lc}, {rc}, {})", span.start))
                }
            }
            _ => Ok(format!("(({lc}) {} ({rc}))", op.as_str())),
        }
    }

    fn as_type_head<'b>(&self, expr: &'b Expr) -> Option<(String, Option<&'b [IndexArg]>)> {
        match &expr.kind {
            ExprKind::Ident(id)
                if id.name == "Self" || self.pkg.structs.contains_key(&id.name) =>
            {
                Some((id.name.clone(), None))
            }
            ExprKind::Bracket { base, args } => {
                if let ExprKind::Ident(id) = &base.kind {
                    if self.pkg.structs.contains_key(&id.name) {
                        return Some((id.name.clone(), Some(args.as_slice())));
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn resolve_bracket_targs(
        &self,
        tparams: &[ResolvedTParam],
        args: &[IndexArg],
        ctx: &FnGenCtx,
    ) -> Vec<TyArg> {
        let mut out = Vec::new();
        for (tp, a) in tparams.iter().zip(args.iter()) {
            let IndexArg::Expr(e) = a else {
                continue;
            };
            if tp.is_ghost_index {
                out.push(TyArg::Const(ConstVal::Expr("ghost".into())));
            } else if tp.is_const {
                if let Some(n) = self.eval_ast_const_usize(e, ctx) {
                    out.push(TyArg::Const(ConstVal::Int(n as i128)));
                } else {
                    out.push(TyArg::Const(ConstVal::Expr("const".into())));
                }
            } else {
                out.push(TyArg::Type(self.expr_as_ty(e, ctx)));
            }
        }
        out
    }

    fn expr_as_ty(&self, expr: &Expr, ctx: &FnGenCtx) -> Ty {
        match &expr.kind {
            ExprKind::Ident(id) => {
                if let Some(p) = prim_ty_by_name(&id.name) {
                    return p;
                }
                if let Some(t) = ctx.ty_map.get(&id.name) {
                    return t.clone();
                }
                if let Some(s) = self.pkg.structs.get(&id.name) {
                    return Ty::Struct {
                        name: s.name.clone(),
                        targs: vec![],
                        kind: s.kind,
                    };
                }
                if let Some(e) = self.pkg.enums.get(&id.name) {
                    return Ty::Enum {
                        name: e.name.clone(),
                        targs: vec![],
                    };
                }
                if let Some(t) = self.pkg.types.get(&id.name) {
                    return t.base_ty.clone();
                }
                Ty::U64
            }
            ExprKind::Bracket { base, args } => {
                if let ExprKind::Ident(id) = &base.kind {
                    if let Some(s) = self.pkg.structs.get(&id.name) {
                        let targs = self.resolve_bracket_targs(&s.tparams, args, ctx);
                        return Ty::Struct {
                            name: s.name.clone(),
                            targs,
                            kind: s.kind,
                        };
                    }
                }
                Ty::U64
            }
            _ => Ty::U64,
        }
    }

    fn resolve_type_expr_in_ctx(&self, te: &TypeExpr, ctx: &FnGenCtx) -> Ty {
        match te {
            TypeExpr::Option { inner, .. } => {
                Ty::Option(Box::new(self.resolve_type_expr_in_ctx(inner, ctx)))
            }
            TypeExpr::Slice { elem, .. } => {
                Ty::Slice(Box::new(self.resolve_type_expr_in_ctx(elem, ctx)))
            }
            TypeExpr::Array { elem, len, .. } => {
                let e = self.resolve_type_expr_in_ctx(elem, ctx);
                let l = self
                    .eval_ast_const_usize(len, ctx)
                    .map(|n| ConstVal::Int(n as i128))
                    .unwrap_or(ConstVal::Int(0));
                Ty::Array {
                    elem: Box::new(e),
                    len: l,
                }
            }
            TypeExpr::ErrorUnion { ok, err, .. } => Ty::ErrorUnion {
                ok: Box::new(self.resolve_type_expr_in_ctx(ok, ctx)),
                err: Box::new(self.resolve_type_expr_in_ctx(err, ctx)),
            },
            TypeExpr::Nom(nom) => {
                let name = nom.path.segments.last().map(|s| s.name.as_str()).unwrap_or("");
                if name == "Self" {
                    return ctx.self_ty.clone().unwrap_or(Ty::Unknown);
                }
                if let Some(p) = prim_ty_by_name(name) {
                    return p;
                }
                if let Some(t) = ctx.ty_map.get(name) {
                    return t.clone();
                }
                if let Some(ti) = self.pkg.types.get(name) {
                    return ti.base_ty.clone();
                }
                if let Some(s) = self.pkg.structs.get(name) {
                    let mut targs = Vec::new();
                    for (tp, a) in s.tparams.iter().zip(nom.args.iter()) {
                        if tp.is_ghost_index {
                            targs.push(TyArg::Const(ConstVal::Expr("ghost".into())));
                        } else if tp.is_const {
                            let val = match a {
                                TypeArg::IntLit(v, _, _) => ConstVal::Int(*v),
                                TypeArg::ConstExpr(e) => self
                                    .eval_ast_const_usize(e, ctx)
                                    .map(|n| ConstVal::Int(n as i128))
                                    .unwrap_or(ConstVal::Int(0)),
                                TypeArg::Type(TypeExpr::Nom(nt)) => {
                                    let kn = nt.path.segments.last().unwrap().name.as_str();
                                    ctx.const_map
                                        .get(kn)
                                        .cloned()
                                        .or_else(|| self.pkg.consts.get(kn).map(|c| c.val.clone()))
                                        .unwrap_or(ConstVal::Int(0))
                                }
                                _ => ConstVal::Int(0),
                            };
                            targs.push(TyArg::Const(val));
                        } else if let TypeArg::Type(t) = a {
                            targs.push(TyArg::Type(self.resolve_type_expr_in_ctx(t, ctx)));
                        }
                    }
                    return Ty::Struct {
                        name: s.name.clone(),
                        targs,
                        kind: s.kind,
                    };
                }
                if let Some(e) = self.pkg.enums.get(name) {
                    return Ty::Enum {
                        name: e.name.clone(),
                        targs: vec![],
                    };
                }
                Ty::U64
            }
        }
    }

    fn eval_ast_const_usize(&self, expr: &Expr, ctx: &FnGenCtx) -> Option<usize> {
        match &expr.kind {
            ExprKind::Lit(Literal::Int(v, _)) => usize::try_from(*v).ok(),
            ExprKind::Ident(id) => {
                if let Some(cv) = ctx.const_map.get(&id.name) {
                    return cv.as_i128().and_then(|v| usize::try_from(v).ok());
                }
                if let Some(ci) = self.pkg.consts.get(&id.name) {
                    return ci.val.as_i128().and_then(|v| usize::try_from(v).ok());
                }
                None
            }
            ExprKind::Paren(e) => self.eval_ast_const_usize(e, ctx),
            ExprKind::Call { callee, args } if args.len() == 1 => {
                if let ExprKind::Ident(id) = &callee.kind {
                    if prim_ty_by_name(&id.name).is_some() {
                        return self.eval_ast_const_usize(&args[0].expr, ctx);
                    }
                }
                None
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.eval_ast_const_usize(left, ctx)?;
                let r = self.eval_ast_const_usize(right, ctx)?;
                match op {
                    BinOp::Add => l.checked_add(r),
                    BinOp::Sub => l.checked_sub(r),
                    BinOp::Mul => l.checked_mul(r),
                    BinOp::Div if r != 0 => Some(l / r),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn infer_block_ty(&self, ctx: &FnGenCtx, block: &Block) -> Ty {
        if let Some(t) = &block.tail {
            self.infer_expr_ty(ctx, t)
        } else {
            Ty::Void
        }
    }

    fn infer_match_ty(&self, ctx: &FnGenCtx, arms: &[MatchArm]) -> Ty {
        for a in arms {
            match &a.body {
                ArmBody::Expr(e) => return self.infer_expr_ty(ctx, e),
                ArmBody::Block(b) => {
                    let t = self.infer_block_ty(ctx, b);
                    if t != Ty::Void {
                        return t;
                    }
                }
                ArmBody::Jump(_) => {}
            }
        }
        Ty::Void
    }

    fn infer_expr_ty(&self, ctx: &FnGenCtx, expr: &Expr) -> Ty {
        match &expr.kind {
            ExprKind::Ident(id) => ctx
                .lookup_local(&id.name)
                .map(|l| l.ty.clone())
                .or_else(|| self.pkg.consts.get(&id.name).map(|c| c.ty.clone()))
                .unwrap_or(Ty::U64),
            ExprKind::Lit(Literal::Bool(_)) => Ty::Bool,
            ExprKind::Lit(Literal::Str(..)) => Ty::Str,
            ExprKind::Lit(Literal::Float(..)) => Ty::F64,
            ExprKind::Binary { op, left, .. } => match op {
                BinOp::And
                | BinOp::Or
                | BinOp::Imply
                | BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge => Ty::Bool,
                _ => self.infer_expr_ty(ctx, left),
            },
            ExprKind::Paren(e) => self.infer_expr_ty(ctx, e),
            _ => Ty::U64,
        }
    }
}

fn infer_type_params(
    param_ty: &Ty,
    arg_ty: &Ty,
    tm: &mut BTreeMap<String, Ty>,
    cm: &mut BTreeMap<String, ConstVal>,
) {
    match (param_ty, arg_ty.unrefine()) {
        (Ty::TypeParam(n), actual) => {
            tm.entry(n.clone()).or_insert_with(|| actual.clone());
        }
        (Ty::Slice(pe), Ty::Slice(ae)) => infer_type_params(pe, ae, tm, cm),
        (Ty::Option(pe), Ty::Option(ae)) => infer_type_params(pe, ae, tm, cm),
        (Ty::Array { elem: pe, len: pl }, Ty::Array { elem: ae, len: al }) => {
            infer_type_params(pe, ae, tm, cm);
            if let ConstVal::Param(p) = pl {
                cm.entry(p.clone()).or_insert_with(|| al.clone());
            }
        }
        _ => {}
    }
}

fn prim_ty_by_name(name: &str) -> Option<Ty> {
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
        "str" => Ty::Str,
        "void" => Ty::Void,
        _ => return None,
    })
}

fn default_c_value(ty: &Ty) -> String {
    match ty.unrefine() {
        Ty::Bool => "true".into(),
        Ty::Void => String::new(),
        Ty::F32 => "0.0f".into(),
        Ty::F64 => "0.0".into(),
        _ => "0".into(),
    }
}

fn mangle_ident(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

fn mangle_ty(ty: &Ty) -> String {
    match ty.unrefine() {
        Ty::Void => "void".into(),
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
        Ty::Str => "str".into(),
        Ty::Slice(e) => format!("sl_{}", mangle_ty(e)),
        Ty::Option(e) => format!("opt_{}", mangle_ty(e)),
        Ty::Array { elem, len } => format!("arr_{}_{}", mangle_ty(elem), mangle_ident(&len.display())),
        Ty::ErrorUnion { ok, err } => format!("res_{}_{}", mangle_ty(ok), mangle_ty(err)),
        Ty::Struct { name, targs, .. } | Ty::Enum { name, targs } => {
            let mut s = mangle_ident(name);
            for a in targs {
                match a {
                    TyArg::Type(t) => {
                        let _ = write!(s, "_{}", mangle_ty(t));
                    }
                    TyArg::Const(ConstVal::Int(n)) => {
                        let _ = write!(s, "_{n}");
                    }
                    TyArg::Const(ConstVal::Bool(b)) => {
                        let _ = write!(s, "_{b}");
                    }
                    TyArg::Const(_) => {}
                }
            }
            s
        }
        Ty::Cap { name } => format!("cap_{}", mangle_ident(name)),
        _ => "any".into(),
    }
}

fn format_c_int_lit(v: i128, ty: &Ty) -> String {
    match ty {
        Ty::U8 => format!("((uint8_t){}U)", v as u8),
        Ty::U16 => format!("((uint16_t){}U)", v as u16),
        Ty::U32 => format!("((uint32_t){}U)", v as u32),
        Ty::U64 | Ty::Usize => format!("((uint64_t){}ULL)", v as u64),
        Ty::I8 => format!("((int8_t)({}))", v as i8),
        Ty::I16 => format!("((int16_t)({}))", v as i16),
        Ty::I32 => format!("((int32_t)({}L))", v as i32),
        Ty::I64 => {
            if v == i64::MIN as i128 {
                "INT64_MIN".into()
            } else {
                format!("((int64_t)({}LL))", v as i64)
            }
        }
        _ => format!("({}ULL)", v as u64),
    }
}

fn format_lit_pat(lp: &LitPat, ty: &Ty) -> String {
    match lp {
        LitPat::Int(v, _, _) => format_c_int_lit(*v, ty),
        LitPat::Char(c, _, _) => format!("(uint32_t){c}U"),
        LitPat::Bool(b, _) => if *b { "true" } else { "false" }.into(),
        LitPat::Str(s, _, _) => format!("\"{}\"", escape_c_string(s.as_bytes())),
        LitPat::ByteStr(b, _, _) => format!("\"{}\"", escape_c_string(b)),
    }
}

fn escape_c_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7E => out.push(b as char),
            _ => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
    out
}

fn unsigned_c_type(ty: &Ty) -> &'static str {
    match ty {
        Ty::U8 | Ty::I8 => "uint8_t",
        Ty::U16 | Ty::I16 => "uint16_t",
        Ty::U32 | Ty::I32 => "uint32_t",
        _ => "uint64_t",
    }
}

fn ty_suffix(ty: &Ty) -> &'static str {
    match ty {
        Ty::U8 => "u8",
        Ty::U16 => "u16",
        Ty::U32 => "u32",
        Ty::U64 | Ty::Usize => "u64",
        Ty::I8 => "i8",
        Ty::I16 => "i16",
        Ty::I32 => "i32",
        _ => "i64",
    }
}

fn checked_arith_helper(op: BinOp, ty: &Ty) -> String {
    let op_name = match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        _ => "add",
    };
    format!("bl_chk_{op_name}_{}", ty_suffix(ty))
}

fn checked_div_helper(op: BinOp, ty: &Ty) -> String {
    let op_name = if op == BinOp::Div { "div" } else { "rem" };
    format!("bl_chk_{op_name}_{}", ty_suffix(ty))
}

fn checked_neg_helper(ty: &Ty) -> String {
    format!("bl_chk_neg_{}", ty_suffix(ty))
}

fn sat_helper(func: AtFn, ty: &Ty) -> String {
    let op = match func {
        AtFn::SatAdd => "add",
        AtFn::SatSub => "sub",
        _ => "mul",
    };
    format!("bl_sat_{op}_{}", ty_suffix(ty))
}

fn path_to_expr_node(path: &bl_ast::Path) -> Expr {
    let mut expr = Expr {
        kind: ExprKind::Ident(path.segments[0].clone()),
        span: path.segments[0].span,
    };
    for seg in &path.segments[1..] {
        expr = Expr {
            kind: ExprKind::Field {
                base: Box::new(expr),
                field: seg.clone(),
            },
            span: path.span,
        };
    }
    expr
}

const C_PRELUDE: &str = r#"/* Generated by BiggerLang v0.1 C11 backend (bl-codegen) */
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <limits.h>

typedef struct { const uint8_t *ptr; uint64_t len; } bl_str;

static _Noreturn void bl_trap(const char *msg, uint32_t offset) {
    fprintf(stderr, "bl runtime trap at byte %u: %s\n", offset, msg);
    abort();
}

static inline float bl_canon_f32(float x) {
    return isnan(x) ? (float)NAN : x;
}

static inline double bl_canon_f64(double x) {
    return isnan(x) ? (double)NAN : x;
}

#define BL_DEF_UCHK(sfx, T, MAXV) \
static inline T bl_chk_add_##sfx(T a, T b, uint32_t off) { \
    T r; if (__builtin_add_overflow(a, b, &r)) bl_trap("unsigned addition overflow", off); return r; \
} \
static inline T bl_chk_sub_##sfx(T a, T b, uint32_t off) { \
    T r; if (__builtin_sub_overflow(a, b, &r)) bl_trap("unsigned subtraction underflow", off); return r; \
} \
static inline T bl_chk_mul_##sfx(T a, T b, uint32_t off) { \
    T r; if (__builtin_mul_overflow(a, b, &r)) bl_trap("unsigned multiplication overflow", off); return r; \
} \
static inline T bl_chk_div_##sfx(T a, T b, uint32_t off) { \
    if (b == 0) bl_trap("division by zero", off); return (T)(a / b); \
} \
static inline T bl_chk_rem_##sfx(T a, T b, uint32_t off) { \
    if (b == 0) bl_trap("remainder by zero", off); return (T)(a % b); \
} \
static inline T bl_sat_add_##sfx(T a, T b) { T r; return __builtin_add_overflow(a, b, &r) ? (T)(MAXV) : r; } \
static inline T bl_sat_sub_##sfx(T a, T b) { T r; return __builtin_sub_overflow(a, b, &r) ? (T)0 : r; } \
static inline T bl_sat_mul_##sfx(T a, T b) { T r; return __builtin_mul_overflow(a, b, &r) ? (T)(MAXV) : r; }

#define BL_DEF_SCHK(sfx, T, MINV, MAXV) \
static inline T bl_chk_add_##sfx(T a, T b, uint32_t off) { \
    T r; if (__builtin_add_overflow(a, b, &r)) bl_trap("signed addition overflow", off); return r; \
} \
static inline T bl_chk_sub_##sfx(T a, T b, uint32_t off) { \
    T r; if (__builtin_sub_overflow(a, b, &r)) bl_trap("signed subtraction overflow", off); return r; \
} \
static inline T bl_chk_mul_##sfx(T a, T b, uint32_t off) { \
    T r; if (__builtin_mul_overflow(a, b, &r)) bl_trap("signed multiplication overflow", off); return r; \
} \
static inline T bl_chk_div_##sfx(T a, T b, uint32_t off) { \
    if (b == 0 || (a == (T)(MINV) && b == (T)-1)) bl_trap("signed division fault", off); return (T)(a / b); \
} \
static inline T bl_chk_rem_##sfx(T a, T b, uint32_t off) { \
    if (b == 0 || (a == (T)(MINV) && b == (T)-1)) bl_trap("signed remainder fault", off); return (T)(a % b); \
} \
static inline T bl_chk_neg_##sfx(T a, uint32_t off) { \
    if (a == (T)(MINV)) bl_trap("signed negation overflow", off); return (T)(-a); \
} \
static inline T bl_sat_add_##sfx(T a, T b) { T r; return __builtin_add_overflow(a, b, &r) ? (b >= 0 ? (T)(MAXV) : (T)(MINV)) : r; } \
static inline T bl_sat_sub_##sfx(T a, T b) { T r; return __builtin_sub_overflow(a, b, &r) ? (b >= 0 ? (T)(MINV) : (T)(MAXV)) : r; } \
static inline T bl_sat_mul_##sfx(T a, T b) { T r; return __builtin_mul_overflow(a, b, &r) ? (((a < 0) ^ (b < 0)) ? (T)(MINV) : (T)(MAXV)) : r; }

BL_DEF_UCHK(u8, uint8_t, UINT8_MAX)
BL_DEF_UCHK(u16, uint16_t, UINT16_MAX)
BL_DEF_UCHK(u32, uint32_t, UINT32_MAX)
BL_DEF_UCHK(u64, uint64_t, UINT64_MAX)
BL_DEF_SCHK(i8, int8_t, INT8_MIN, INT8_MAX)
BL_DEF_SCHK(i16, int16_t, INT16_MIN, INT16_MAX)
BL_DEF_SCHK(i32, int32_t, INT32_MIN, INT32_MAX)
BL_DEF_SCHK(i64, int64_t, INT64_MIN, INT64_MAX)
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use bl_diag::{DiagBag, FileId};
    use bl_mir::lower_package;
    use bl_parser::{parse_file, ParseOptions};
    use bl_typeck::check_package;
    use bl_verify::verify_program;

    fn build_mir_and_cert(name: &str, src: &str) -> (MirProgram, MirCert) {
        let mut diags = DiagBag::new();
        let file = parse_file(src, FileId(0), ParseOptions::default()).expect("parse");
        let pkg = resolve_package(name, vec![(FileId(0), file)], false, &mut diags);
        check_package(&pkg, &mut diags);
        assert!(diags.is_empty(), "tier0 errors: {:?}", diags.into_vec());
        let mir = lower_package(&pkg);
        let report = verify_program(&mir, &mut diags);
        assert_eq!(report.failed_vcs, 0, "verify failed: {:?}", diags.into_vec());
        assert_eq!(report.unproved_vcs, 0, "unproved VCs");
        (mir, report.cert)
    }

    fn build_mir_tier0(name: &str, src: &str) -> MirProgram {
        let mut diags = DiagBag::new();
        let file = parse_file(src, FileId(0), ParseOptions::default()).expect("parse");
        let pkg = resolve_package(name, vec![(FileId(0), file)], false, &mut diags);
        check_package(&pkg, &mut diags);
        assert!(diags.is_empty(), "tier0 errors: {:?}", diags.into_vec());
        lower_package(&pkg)
    }

    #[test]
    fn compiles_and_executes_ringbuf_showcase_natively_and_erases_only_in_release_verified() {
        let src = include_str!("../../../examples/ringbuf/ringbuf.bl");
        let (mir, cert) = build_mir_and_cert("ringbuf", src);

        let tmp_dir = std::env::temp_dir().join("bl_codegen_test_ringbuf");
        let _ = fs::create_dir_all(&tmp_dir);

        // 1. Default debug build keeps EVERY check (elided_checks == 0)!
        let dbg_bin = tmp_dir.join("ringbuf_dbg");
        let dbg_opts = CodegenOptions {
            release: false,
            verified: false,
            emit_test_runner: true,
            ..Default::default()
        };
        let dbg_art = compile_to_binary(&mir, Some(&cert), &dbg_opts, &dbg_bin).expect("dbg build");
        assert_eq!(dbg_art.elided_checks, 0, "debug build must never elide checks");
        assert!(dbg_art.total_checks > 0, "ringbuf must emit runtime checks");

        let out = Command::new(&dbg_bin).output().expect("run dbg bin");
        assert!(
            out.status.success(),
            "native ringbuf_dbg failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("test ring_fifo ... ok"), "stdout: {stdout}");

        // 2. `--release` WITHOUT `--verified` STILL keeps every check (R73)!
        let rel_out = emit_c(
            &mir,
            Some(&cert),
            &CodegenOptions {
                release: true,
                verified: false,
                emit_test_runner: true,
                ..Default::default()
            },
        )
        .expect("rel emit");
        assert_eq!(rel_out.elided_checks, 0, "R73: --release alone must not elide checks");

        // 3. `--release --verified` WITH MirCert elides certified checks and still runs cleanly!
        let ver_bin = tmp_dir.join("ringbuf_ver");
        let ver_art = compile_to_binary(
            &mir,
            Some(&cert),
            &CodegenOptions {
                release: true,
                verified: true,
                emit_test_runner: true,
                ..Default::default()
            },
            &ver_bin,
        )
        .expect("verified build");
        assert!(
            ver_art.elided_checks > 0,
            "expected --release --verified to elide certified checks (total={})",
            ver_art.total_checks
        );
        let out2 = Command::new(&ver_bin).output().expect("run ver bin");
        assert!(out2.status.success(), "native ringbuf_ver failed");
    }

    #[test]
    fn compiles_ledger_and_frame_parser_and_dependent_types_natively() {
        let tmp_dir = std::env::temp_dir().join("bl_codegen_test_all");
        let _ = fs::create_dir_all(&tmp_dir);

        // Ledger compiles to native C11 object file cleanly!
        let ledger_src = include_str!("../../../examples/ledger/ledger.bl");
        let (ledger_mir, ledger_cert) = build_mir_and_cert("ledger", ledger_src);
        let ledger_obj = tmp_dir.join("ledger.o");
        compile_to_binary(
            &ledger_mir,
            Some(&ledger_cert),
            &CodegenOptions {
                release: true,
                verified: true,
                object_only: true,
                ..Default::default()
            },
            &ledger_obj,
        )
        .expect("ledger native object build");
        assert!(ledger_obj.exists());

        // Frame parser verifies cleanly with MirCert AND its native test executes cleanly!
        let fp_lib_src = include_str!("../../../examples/frame_parser/frame_parser.bl");
        let (fp_lib_mir, fp_lib_cert) = build_mir_and_cert("frame_parser", fp_lib_src);
        let fp_obj = tmp_dir.join("frame_parser.o");
        let fp_lib_art = compile_to_binary(
            &fp_lib_mir,
            Some(&fp_lib_cert),
            &CodegenOptions {
                release: true,
                verified: true,
                object_only: true,
                ..Default::default()
            },
            &fp_obj,
        )
        .expect("frame_parser verified object build");
        assert!(fp_lib_art.elided_checks > 0);

        let mut fp_src = fp_lib_src.to_string();
        fp_src.push_str(
            r#"
@test
fn native_parse_roundtrip() {
    let raw: [u8; 7] = [1, 0, 3, 60, 10, 20, 30];
    let s: [u8] = raw[0..7];
    var out = frames_new();
    parse_all(s, inout out).expect("valid frame");
    assert out.count == 1;
    let body = payload_bytes(out, s, 0);
    assert body.len == 3;
    assert body[0] == 10;
    assert body[2] == 30;
}
"#,
        );
        let fp_mir = build_mir_tier0("frame_parser", &fp_src);
        let fp_bin = tmp_dir.join("frame_parser_test");
        compile_to_binary(
            &fp_mir,
            None,
            &CodegenOptions {
                release: false,
                verified: false,
                emit_test_runner: true,
                ..Default::default()
            },
            &fp_bin,
        )
        .expect("frame_parser native build");
        let out = Command::new(&fp_bin).output().expect("run frame_parser");
        assert!(
            out.status.success(),
            "frame_parser native test failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        // R83 Dependent types (`Fin[n]`, Π-types, Σ-types, `SliceOf[T, ghost n]`) verify AND execute natively!
        let dep_lib = r#"
type Fin[ghost n: usize] = usize where self < n;

pub struct Range {
    pub lo: usize,
    pub hi: usize where lo <= hi,
}

pub view struct SliceOf[T, ghost n: usize] {
    pub data: [T],
    invariant self.data.len == n;
}

pub fn get(xs: [u64], i: Fin[xs.len]) -> (r: u64 where r == xs[i]) {
    xs[i]
}

pub fn clamp(x: usize, lo: usize, hi: usize where lo <= hi) -> (r: usize where lo <= r && r <= hi) {
    if x < lo { lo } else if x > hi { hi } else { x }
}

pub fn wrap_slice(xs: [u64]) -> SliceOf[u64, xs.len] from xs {
    SliceOf[u64, xs.len] { data: xs }
}
"#;
        let (dep_lib_mir, dep_lib_cert) = build_mir_and_cert("dep_native", dep_lib);
        let dep_obj = tmp_dir.join("dep_native.o");
        let dep_lib_art = compile_to_binary(
            &dep_lib_mir,
            Some(&dep_lib_cert),
            &CodegenOptions {
                release: true,
                verified: true,
                object_only: true,
                ..Default::default()
            },
            &dep_obj,
        )
        .expect("dependent types verified object build");
        assert!(dep_lib_art.elided_checks > 0, "Fin[xs.len] bounds check in get() must be elided!");

        let dep_test = format!(
            "{dep_lib}\n@test\nfn native_dependent_types() {{\n    let arr: [u64; 4] = [100, 200, 300, 400];\n    let s: [u64] = arr[0..4];\n    let w = wrap_slice(s);\n    assert w.data.len == 4;\n    let idx: usize = clamp(99, 0, s.len - 1);\n    assert get(s, idx) == 400;\n    let r = Range {{ lo: 2, hi: 9 }};\n    assert r.hi - r.lo == 7;\n}}\n"
        );
        let dep_mir = build_mir_tier0("dep_native", &dep_test);
        let dep_bin = tmp_dir.join("dep_native_test");
        compile_to_binary(
            &dep_mir,
            None,
            &CodegenOptions {
                release: false,
                verified: false,
                emit_test_runner: true,
                ..Default::default()
            },
            &dep_bin,
        )
        .expect("dependent types native build");
        let out = Command::new(&dep_bin).output().expect("run dep_native");
        assert!(
            out.status.success(),
            "dependent types native test failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
