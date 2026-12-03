use bl_ast::*;
use bl_diag::{Diagnostic, FileId};
use bl_parser::{parse_file, ParseOptions};

const MAX_COL: usize = 100;
const MAX_FN_BODY_LINES: usize = 70;

/// Result of formatting a BiggerLang source file.
#[derive(Debug, Clone)]
pub struct FormatResult {
    pub formatted: String,
    pub changed: bool,
    pub diagnostics: Vec<Diagnostic>,
}

/// Format a BiggerLang file into its single canonical layout (§1) and check `F070`.
pub fn format_source(source: &str, file: FileId, opts: ParseOptions) -> Result<FormatResult, Diagnostic> {
    let ast = parse_file(source, file, opts)?;
    let mut diags = Vec::new();
    let formatted = format_file(&ast, &mut diags);
    let changed = formatted != source;
    Ok(FormatResult {
        formatted,
        changed,
        diagnostics: diags,
    })
}

/// Format a parsed AST into canonical BiggerLang source and emit `F070` if any fn body > 70 lines.
pub fn format_file(file: &File, diags: &mut Vec<Diagnostic>) -> String {
    let mut fmt = Formatter {
        out: String::with_capacity(4096),
        indent: 0,
        diags,
    };
    fmt.emit_file(file);
    fmt.out
}

struct Formatter<'a> {
    out: String,
    indent: usize,
    diags: &'a mut Vec<Diagnostic>,
}

impl<'a> Formatter<'a> {
    fn push_indent(&mut self) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn emit_file(&mut self, file: &File) {
        let mut prev_group: Option<u8> = None;
        for (i, item) in file.items.iter().enumerate() {
            let group = item_group(&item.decl);
            if i > 0 {
                let same_compact = matches!(
                    (prev_group, group),
                    (Some(1), 1) | (Some(2), 2) | (Some(3), 3) | (Some(4), 4)
                );
                if same_compact {
                    self.out.push('\n');
                } else {
                    self.out.push_str("\n\n");
                }
            }
            self.emit_item(item);
            prev_group = Some(group);
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn emit_item(&mut self, item: &Item) {
        for attr in &item.attrs {
            self.push_indent();
            self.out.push_str(attr.kind.as_str());
            if let Some(args) = &attr.args {
                self.out.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    match a {
                        AttrArg::Ident(id) => self.out.push_str(&id.name),
                        AttrArg::Int(_, raw, _) => self.out.push_str(raw),
                    }
                }
                self.out.push(')');
            }
            self.out.push('\n');
        }
        self.push_indent();
        if item.is_pub {
            self.out.push_str("pub ");
        }
        match &item.decl {
            Decl::Use(u) => {
                self.out.push_str("use ");
                self.out.push_str(&u.path.dotted());
                self.out.push(';');
            }
            Decl::Const(c) => {
                self.out.push_str("const ");
                self.out.push_str(&c.name.name);
                self.out.push_str(": ");
                self.out.push_str(&fmt_type(&c.ty));
                self.out.push_str(" = ");
                self.out.push_str(&self.fmt_expr(&c.value, self.indent));
                self.out.push(';');
            }
            Decl::Type(t) => {
                self.out.push_str("type ");
                self.out.push_str(&t.name.name);
                self.out.push_str(&fmt_tparams(&t.tparams));
                self.out.push_str(" = ");
                self.out.push_str(&fmt_type(&t.ty));
                if let Some(r) = &t.refinement {
                    self.out.push_str(" where ");
                    self.out.push_str(&self.fmt_expr(r, self.indent));
                }
                self.out.push(';');
            }
            Decl::Struct(s) => self.emit_struct(s),
            Decl::Enum(e) => self.emit_enum(e),
            Decl::Trait(t) => self.emit_trait(t),
            Decl::Impl(im) => self.emit_impl(im),
            Decl::Cap(c) => self.emit_cap(c),
            Decl::Fn(f) => self.emit_fn(f, false),
            Decl::Lemma(l) => self.emit_lemma(l, false),
            Decl::ComptimeAssert(ca) => {
                self.out.push_str("comptime assert ");
                self.out.push_str(&self.fmt_expr(&ca.expr, self.indent));
                self.out.push(';');
            }
        }
    }

    fn emit_struct(&mut self, s: &StructDecl) {
        match s.kind {
            StructKind::Plain => {}
            StructKind::Linear => self.out.push_str("linear "),
            StructKind::View => self.out.push_str("view "),
        }
        self.out.push_str("struct ");
        self.out.push_str(&s.name.name);
        self.out.push_str(&fmt_tparams(&s.tparams));
        if s.fields.is_empty() && s.invariants.is_empty() {
            self.out.push_str(" {}");
            return;
        }
        self.out.push_str(" {\n");
        self.indent += 1;
        for f in &s.fields {
            self.push_indent();
            if f.is_pub {
                self.out.push_str("pub ");
            }
            if f.is_ghost {
                self.out.push_str("ghost ");
            }
            self.out.push_str(&f.name.name);
            self.out.push_str(": ");
            self.out.push_str(&fmt_type(&f.ty));
            if let Some(w) = &f.where_clause {
                self.out.push_str(" where ");
                self.out.push_str(&self.fmt_expr(w, self.indent));
            }
            self.out.push_str(",\n");
        }
        for inv in &s.invariants {
            self.push_indent();
            self.out.push_str("invariant ");
            self.out.push_str(&self.fmt_expr(inv, self.indent));
            self.out.push_str(";\n");
        }
        self.indent -= 1;
        self.push_indent();
        self.out.push('}');
    }

    fn emit_enum(&mut self, e: &EnumDecl) {
        self.out.push_str("enum ");
        self.out.push_str(&e.name.name);
        self.out.push_str(&fmt_tparams(&e.tparams));
        if e.variants.is_empty() {
            self.out.push_str(" {}");
            return;
        }
        let inline_parts: Vec<String> = e.variants.iter().map(fmt_variant).collect();
        let inline = format!(" {{ {} }}", inline_parts.join(", "));
        let cur_line_len = self
            .out
            .rsplit('\n')
            .next()
            .map(|l| l.len())
            .unwrap_or(0);
        if cur_line_len + inline.len() <= MAX_COL {
            self.out.push_str(&inline);
        } else {
            self.out.push_str(" {\n");
            self.indent += 1;
            for part in inline_parts {
                self.push_indent();
                self.out.push_str(&part);
                self.out.push_str(",\n");
            }
            self.indent -= 1;
            self.push_indent();
            self.out.push('}');
        }
    }

    fn emit_trait(&mut self, t: &TraitDecl) {
        self.out.push_str("trait ");
        self.out.push_str(&t.name.name);
        self.out.push_str(" {\n");
        self.indent += 1;
        for (i, item) in t.items.iter().enumerate() {
            if i > 0 {
                self.out.push('\n');
            }
            self.push_indent();
            match item {
                TraitItem::Fn(f) => self.emit_fn(f, false),
                TraitItem::Lemma(l) => self.emit_lemma(l, false),
            }
            self.out.push('\n');
        }
        self.indent -= 1;
        self.push_indent();
        self.out.push('}');
    }

    fn emit_impl(&mut self, im: &ImplDecl) {
        self.out.push_str("impl");
        self.out.push_str(&fmt_tparams(&im.tparams));
        self.out.push(' ');
        self.out.push_str(&fmt_nom_type(&im.head));
        if let Some(target) = &im.target {
            self.out.push_str(" for ");
            self.out.push_str(&fmt_nom_type(target));
        }
        self.out.push_str(" {\n");
        self.indent += 1;
        for (i, item) in im.items.iter().enumerate() {
            if i > 0 {
                self.out.push('\n');
            }
            self.push_indent();
            if item.is_pub {
                self.out.push_str("pub ");
            }
            match &item.kind {
                ImplItemKind::Fn(f) => self.emit_fn(f, false),
                ImplItemKind::Lemma(l) => self.emit_lemma(l, false),
            }
            self.out.push('\n');
        }
        self.indent -= 1;
        self.push_indent();
        self.out.push('}');
    }

    fn emit_cap(&mut self, c: &CapDecl) {
        self.out.push_str("cap ");
        self.out.push_str(&c.name.name);
        self.out.push_str(" {\n");
        self.indent += 1;
        for f in &c.fields {
            self.push_indent();
            self.out.push_str(&f.name.name);
            self.out.push_str(": ");
            self.out.push_str(&f.path.dotted());
            self.out.push_str(",\n");
        }
        for m in &c.methods {
            self.push_indent();
            self.emit_fn(m, false);
            self.out.push('\n');
        }
        self.indent -= 1;
        self.push_indent();
        self.out.push('}');
    }

    fn emit_fn(&mut self, f: &FnDecl, _leading_indent: bool) {
        match f.kind {
            FnKind::Normal => {}
            FnKind::Ghost => self.out.push_str("ghost "),
            FnKind::Comptime => self.out.push_str("comptime "),
        }
        self.out.push_str("fn ");
        self.out.push_str(&f.name.name);
        self.out.push_str(&fmt_tparams(&f.tparams));

        let param_strs: Vec<String> = f.params.iter().map(fmt_param).collect();
        let ret_str = f
            .ret
            .as_ref()
            .map(|r| format!(" {}", fmt_ret_type(r)))
            .unwrap_or_default();
        let inline_sig = format!("({}){}", param_strs.join(", "), ret_str);
        let cur_line_len = self
            .out
            .rsplit('\n')
            .next()
            .map(|l| l.len())
            .unwrap_or(0);
        let suffix_len = if f.body.is_some() && f.clauses.is_empty() {
            2
        } else {
            1
        };

        if param_strs.is_empty() || cur_line_len + inline_sig.len() + suffix_len <= MAX_COL {
            self.out.push_str(&inline_sig);
        } else {
            self.out.push_str("(\n");
            self.indent += 1;
            for p in &param_strs {
                self.push_indent();
                self.out.push_str(p);
                self.out.push_str(",\n");
            }
            self.indent -= 1;
            self.push_indent();
            self.out.push(')');
            self.out.push_str(&ret_str);
        }

        if f.clauses.is_empty() {
            if let Some(body) = &f.body {
                self.out.push(' ');
                self.emit_fn_body(body, f.span);
            } else {
                self.out.push(';');
            }
        } else {
            self.out.push('\n');
            self.indent += 1;
            for c in &f.clauses {
                self.push_indent();
                match c.kind {
                    ClauseKind::Requires => self.out.push_str("requires "),
                    ClauseKind::Ensures => self.out.push_str("ensures "),
                    ClauseKind::EnsuresErr => self.out.push_str("ensures err "),
                    ClauseKind::Decreases => self.out.push_str("decreases "),
                }
                self.out.push_str(&self.fmt_expr(&c.expr, self.indent));
                self.out.push('\n');
            }
            self.indent -= 1;
            if let Some(body) = &f.body {
                self.push_indent();
                self.emit_fn_body(body, f.span);
            } else {
                self.push_indent();
                self.out.push(';');
            }
        }
    }

    fn emit_lemma(&mut self, l: &LemmaDecl, _leading_indent: bool) {
        self.out.push_str("lemma ");
        self.out.push_str(&l.name.name);
        self.out.push_str(&fmt_tparams(&l.tparams));
        let param_strs: Vec<String> = l.params.iter().map(fmt_param).collect();
        self.out.push('(');
        self.out.push_str(&param_strs.join(", "));
        self.out.push(')');
        if !l.clauses.is_empty() {
            self.out.push('\n');
            self.indent += 1;
            for c in &l.clauses {
                self.push_indent();
                match c.kind {
                    ClauseKind::Requires => self.out.push_str("requires "),
                    ClauseKind::Ensures => self.out.push_str("ensures "),
                    ClauseKind::EnsuresErr => self.out.push_str("ensures err "),
                    ClauseKind::Decreases => self.out.push_str("decreases "),
                }
                self.out.push_str(&self.fmt_expr(&c.expr, self.indent));
                self.out.push('\n');
            }
            self.indent -= 1;
            if let Some(body) = &l.body {
                self.push_indent();
                self.emit_fn_body(body, l.span);
            } else {
                self.push_indent();
                self.out.push(';');
            }
        } else if let Some(body) = &l.body {
            self.out.push(' ');
            self.emit_fn_body(body, l.span);
        } else {
            self.out.push(';');
        }
    }

    fn emit_fn_body(&mut self, body: &Block, fn_span: bl_diag::Span) {
        let before = self.out.len();
        self.emit_block(body, true);
        let body_text = &self.out[before..];
        let body_lines = body_text.lines().count();
        if body_lines > MAX_FN_BODY_LINES {
            self.diags.push(Diagnostic::new(
                "F070",
                fn_span,
                format!(
                    "function body has {body_lines} lines, exceeding the 70-line limit"
                ),
            ));
        }
    }

    fn emit_block(&mut self, block: &Block, normalize_final_return: bool) {
        if block.stmts.is_empty() && block.tail.is_none() {
            self.out.push_str("{}");
            return;
        }
        self.out.push_str("{\n");
        self.indent += 1;

        // Canonical §1 rule: normalize final `return e;` to tail expression `e`.
        let mut stmts_slice = block.stmts.as_slice();
        let mut synthetic_tail: Option<&Expr> = None;
        if normalize_final_return && block.tail.is_none() {
            if let Some((Stmt::Return(Some(expr), _), rest)) = stmts_slice.split_last() {
                stmts_slice = rest;
                synthetic_tail = Some(expr);
            }
        }

        for st in stmts_slice {
            self.push_indent();
            self.emit_stmt(st);
            self.out.push('\n');
        }
        if let Some(tail) = block.tail.as_deref().or(synthetic_tail) {
            self.push_indent();
            self.out.push_str(&self.fmt_expr(tail, self.indent));
            self.out.push('\n');
        }
        self.indent -= 1;
        self.push_indent();
        self.out.push('}');
    }

    fn emit_stmt(&mut self, st: &Stmt) {
        match st {
            Stmt::Let {
                is_ghost,
                pattern,
                ty,
                init,
                else_block,
                ..
            } => {
                if *is_ghost {
                    self.out.push_str("ghost ");
                }
                self.out.push_str("let ");
                self.out.push_str(&fmt_pattern(pattern));
                if let Some(t) = ty {
                    self.out.push_str(": ");
                    self.out.push_str(&fmt_type(t));
                }
                self.out.push_str(" = ");
                self.out.push_str(&self.fmt_expr(init, self.indent));
                if let Some(eb) = else_block {
                    self.out.push_str(" else ");
                    self.emit_block(eb, false);
                }
                self.out.push(';');
            }
            Stmt::Var {
                is_ghost,
                name,
                ty,
                init,
                ..
            } => {
                if *is_ghost {
                    self.out.push_str("ghost ");
                }
                self.out.push_str("var ");
                self.out.push_str(&name.name);
                if let Some(t) = ty {
                    self.out.push_str(": ");
                    self.out.push_str(&fmt_type(t));
                }
                self.out.push_str(" = ");
                self.out.push_str(&self.fmt_expr(init, self.indent));
                self.out.push(';');
            }
            Stmt::Assign {
                target, op, value, ..
            } => {
                self.out.push_str(&self.fmt_expr(target, self.indent));
                self.out.push(' ');
                self.out.push_str(op.as_str());
                self.out.push(' ');
                self.out.push_str(&self.fmt_expr(value, self.indent));
                self.out.push(';');
            }
            Stmt::Expr { expr, has_semi, .. } => {
                self.out.push_str(&self.fmt_expr(expr, self.indent));
                if *has_semi {
                    self.out.push(';');
                }
            }
            Stmt::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                self.out.push_str("if ");
                self.out.push_str(&self.fmt_expr(cond, self.indent));
                self.out.push(' ');
                self.emit_block(then_block, false);
                if let Some(eb) = else_branch {
                    self.out.push_str(" else ");
                    match eb {
                        StmtElse::Block(b) => self.emit_block(b, false),
                        StmtElse::If(s) => self.emit_stmt(s),
                    }
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.emit_match(scrutinee, arms);
            }
            Stmt::Block(b) => self.emit_block(b, false),
            Stmt::While {
                cond,
                invariants,
                decreases,
                bound,
                body,
                ..
            } => {
                self.out.push_str("while ");
                self.out.push_str(&self.fmt_expr(cond, self.indent));
                let has_clauses = !invariants.is_empty() || decreases.is_some() || bound.is_some();
                if has_clauses {
                    self.out.push('\n');
                    self.indent += 1;
                    for inv in invariants {
                        self.push_indent();
                        self.out.push_str("invariant ");
                        self.out.push_str(&self.fmt_expr(inv, self.indent));
                        self.out.push('\n');
                    }
                    if let Some(dec) = decreases {
                        self.push_indent();
                        self.out.push_str("decreases ");
                        self.out.push_str(&self.fmt_expr(dec, self.indent));
                        self.out.push('\n');
                    }
                    if let Some(bnd) = bound {
                        self.push_indent();
                        self.out.push_str("bound ");
                        self.out.push_str(&self.fmt_expr(bnd, self.indent));
                        self.out.push('\n');
                    }
                    self.indent -= 1;
                    self.push_indent();
                } else {
                    self.out.push(' ');
                }
                self.emit_block(body, false);
            }
            Stmt::For {
                var,
                iter_lo,
                iter_hi,
                invariants,
                body,
                ..
            } => {
                self.out.push_str("for ");
                self.out.push_str(&var.name);
                self.out.push_str(" in ");
                self.out.push_str(&self.fmt_expr(iter_lo, self.indent));
                if let Some((hi, inclusive)) = iter_hi {
                    self.out.push_str(if *inclusive { "..=" } else { ".." });
                    self.out.push_str(&self.fmt_expr(hi, self.indent));
                }
                if !invariants.is_empty() {
                    self.out.push('\n');
                    self.indent += 1;
                    for inv in invariants {
                        self.push_indent();
                        self.out.push_str("invariant ");
                        self.out.push_str(&self.fmt_expr(inv, self.indent));
                        self.out.push('\n');
                    }
                    self.indent -= 1;
                    self.push_indent();
                } else {
                    self.out.push(' ');
                }
                self.emit_block(body, false);
            }
            Stmt::With { bindings, body, .. } => {
                self.out.push_str("with ");
                for (i, b) in bindings.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    match b.mode {
                        RetMode::Value => {}
                        RetMode::Inout => self.out.push_str("inout "),
                        RetMode::Cap => self.out.push_str("cap "),
                    }
                    self.out.push_str(&b.name.name);
                    self.out.push_str(" = ");
                    self.out.push_str(&self.fmt_expr(&b.expr, self.indent));
                }
                self.out.push(' ');
                self.emit_block(body, false);
            }
            Stmt::Scope {
                cap_name,
                spawns,
                join_block,
                ..
            } => {
                self.out.push_str("scope cap ");
                self.out.push_str(&cap_name.name);
                self.out.push_str(" {\n");
                self.indent += 1;
                for sp in spawns {
                    self.push_indent();
                    self.out.push_str("spawn ");
                    self.out.push_str(&sp.name.name);
                    self.out.push_str(" = ");
                    self.out.push_str(&sp.callee.dotted());
                    self.out.push('(');
                    let args: Vec<String> = sp
                        .args
                        .iter()
                        .map(|a| self.fmt_arg(a, self.indent))
                        .collect();
                    self.out.push_str(&args.join(", "));
                    self.out.push_str(");\n");
                }
                self.indent -= 1;
                self.push_indent();
                self.out.push_str("} join ");
                self.emit_block(join_block, false);
            }
            Stmt::Return(val, _) => {
                self.out.push_str("return");
                if let Some(e) = val {
                    self.out.push(' ');
                    self.out.push_str(&self.fmt_expr(e, self.indent));
                }
                self.out.push(';');
            }
            Stmt::Fail(val, _) => {
                self.out.push_str("fail ");
                self.out.push_str(&self.fmt_expr(val, self.indent));
                self.out.push(';');
            }
            Stmt::Break(_) => self.out.push_str("break;"),
            Stmt::Continue(_) => self.out.push_str("continue;"),
            Stmt::Assert(e, _) => {
                self.out.push_str("assert ");
                self.out.push_str(&self.fmt_expr(e, self.indent));
                self.out.push(';');
            }
            Stmt::Defer { is_err, body, .. } => {
                self.out
                    .push_str(if *is_err { "errdefer " } else { "defer " });
                match body {
                    DeferBody::Block(b) => self.emit_block(b, false),
                    DeferBody::Expr(e) => {
                        self.out.push_str(&self.fmt_expr(e, self.indent));
                        self.out.push(';');
                    }
                }
            }
        }
    }

    fn emit_match(&mut self, scrutinee: &Expr, arms: &[MatchArm]) {
        self.out.push_str("match ");
        self.out.push_str(&self.fmt_expr(scrutinee, self.indent));
        self.out.push_str(" {\n");
        self.indent += 1;
        for arm in arms {
            self.push_indent();
            self.out.push_str(&fmt_pattern(&arm.pattern));
            if let Some(g) = &arm.guard {
                self.out.push_str(" if ");
                self.out.push_str(&self.fmt_expr(g, self.indent));
            }
            self.out.push_str(" => ");
            match &arm.body {
                ArmBody::Block(b) => {
                    self.emit_block(b, false);
                    self.out.push('\n');
                }
                ArmBody::Expr(e) => {
                    self.out.push_str(&self.fmt_expr(e, self.indent));
                    self.out.push_str(",\n");
                }
                ArmBody::Jump(j) => {
                    self.out.push_str(&self.fmt_jump(j, self.indent));
                    self.out.push_str(",\n");
                }
            }
        }
        self.indent -= 1;
        self.push_indent();
        self.out.push('}');
    }

    fn fmt_jump(&self, j: &JumpStmt, indent: usize) -> String {
        match j {
            JumpStmt::Return(None, _) => "return".into(),
            JumpStmt::Return(Some(e), _) => format!("return {}", self.fmt_expr(e, indent)),
            JumpStmt::Fail(e, _) => format!("fail {}", self.fmt_expr(e, indent)),
            JumpStmt::Break(_) => "break".into(),
            JumpStmt::Continue(_) => "continue".into(),
        }
    }

    fn fmt_arg(&self, a: &Arg, indent: usize) -> String {
        if a.explicit_mode {
            format!("{} {}", a.mode.as_str(), self.fmt_expr(&a.expr, indent))
        } else {
            self.fmt_expr(&a.expr, indent)
        }
    }

    fn fmt_expr(&self, expr: &Expr, indent: usize) -> String {
        match &expr.kind {
            ExprKind::Lit(lit) => match lit {
                Literal::Int(_, raw)
                | Literal::Float(_, raw)
                | Literal::Char(_, raw)
                | Literal::Str(_, raw)
                | Literal::ByteStr(_, raw) => raw.clone(),
                Literal::Bool(b) => {
                    if *b {
                        "true".into()
                    } else {
                        "false".into()
                    }
                }
            },
            ExprKind::Ident(id) => id.name.clone(),
            ExprKind::DotIdent(id) => format!(".{}", id.name),
            ExprKind::Paren(e) => format!("({})", self.fmt_expr(e, indent)),
            ExprKind::ArrayList(es) => {
                let parts: Vec<String> = es.iter().map(|e| self.fmt_expr(e, indent)).collect();
                format!("[{}]", parts.join(", "))
            }
            ExprKind::ArrayRepeat { elem, len } => {
                format!(
                    "[{}; {}]",
                    self.fmt_expr(elem, indent),
                    self.fmt_expr(len, indent)
                )
            }
            ExprKind::Binary { op, left, right } => {
                format!(
                    "{} {} {}",
                    self.fmt_expr(left, indent),
                    op.as_str(),
                    self.fmt_expr(right, indent)
                )
            }
            ExprKind::Unary { op, expr } => match op {
                UnaryOp::Try | UnaryOp::Copy => {
                    format!("{} {}", op.as_str(), self.fmt_expr(expr, indent))
                }
                _ => format!("{}{}", op.as_str(), self.fmt_expr(expr, indent)),
            },
            ExprKind::Field { base, field } => {
                format!("{}.{}", self.fmt_expr(base, indent), field.name)
            }
            ExprKind::Call { callee, args } => {
                let a: Vec<String> = args.iter().map(|x| self.fmt_arg(x, indent)).collect();
                format!("{}({})", self.fmt_expr(callee, indent), a.join(", "))
            }
            ExprKind::Bracket { base, args } => {
                let a: Vec<String> = args
                    .iter()
                    .map(|x| match x {
                        IndexArg::Expr(e) => self.fmt_expr(e, indent),
                        IndexArg::Range {
                            lo, hi, inclusive, ..
                        } => {
                            let l = lo
                                .as_ref()
                                .map(|e| self.fmt_expr(e, indent))
                                .unwrap_or_default();
                            let h = hi
                                .as_ref()
                                .map(|e| self.fmt_expr(e, indent))
                                .unwrap_or_default();
                            format!("{}{}{}", l, if *inclusive { "..=" } else { ".." }, h)
                        }
                    })
                    .collect();
                format!("{}[{}]", self.fmt_expr(base, indent), a.join(", "))
            }
            ExprKind::StructLit { head, fields } => {
                let h = self.fmt_expr(head, indent);
                if fields.is_empty() {
                    return format!("{h} {{}}");
                }
                let fs: Vec<String> = fields
                    .iter()
                    .map(|f| match &f.value {
                        Some(v) => format!("{}: {}", f.name.name, self.fmt_expr(v, indent)),
                        None => f.name.name.clone(),
                    })
                    .collect();
                format!("{h} {{ {} }}", fs.join(", "))
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = self.fmt_expr(cond, indent);
                if then_block.stmts.is_empty() {
                    if let (Some(t), ElseBranch::Block(eb)) =
                        (&then_block.tail, else_branch.as_ref())
                    {
                        if eb.stmts.is_empty() {
                            if let Some(e) = &eb.tail {
                                let inline = format!(
                                    "if {} {{ {} }} else {{ {} }}",
                                    c,
                                    self.fmt_expr(t, indent),
                                    self.fmt_expr(e, indent)
                                );
                                if indent * 4 + inline.len() <= MAX_COL {
                                    return inline;
                                }
                            }
                        }
                    }
                }
                let mut sub_diags = Vec::new();
                let mut sub = Formatter {
                    out: String::new(),
                    indent,
                    diags: &mut sub_diags,
                };
                sub.out.push_str("if ");
                sub.out.push_str(&c);
                sub.out.push(' ');
                sub.emit_block(then_block, false);
                sub.out.push_str(" else ");
                match else_branch.as_ref() {
                    ElseBranch::Block(b) => sub.emit_block(b, false),
                    ElseBranch::If(e) => sub.out.push_str(&self.fmt_expr(e, indent)),
                }
                sub.out
            }
            ExprKind::Match { scrutinee, arms } => {
                let mut sub_diags = Vec::new();
                let mut sub = Formatter {
                    out: String::new(),
                    indent,
                    diags: &mut sub_diags,
                };
                sub.emit_match(scrutinee, arms);
                sub.out
            }
            ExprKind::Quant {
                kind,
                var,
                range,
                body,
            } => {
                let kw = match kind {
                    QuantKind::Forall => "forall",
                    QuantKind::Exists => "exists",
                };
                format!(
                    "{kw}({} in {}{}{}: {})",
                    var.name,
                    self.fmt_expr(&range.lo, indent),
                    if range.inclusive { "..=" } else { ".." },
                    self.fmt_expr(&range.hi, indent),
                    self.fmt_expr(body, indent)
                )
            }
            ExprKind::Reduce {
                kind,
                var,
                range,
                body,
            } => {
                let kw = match kind {
                    ReduceKind::Sum => "@sum",
                    ReduceKind::Count => "@count",
                };
                format!(
                    "{kw}({} in {}{}{}: {})",
                    var.name,
                    self.fmt_expr(&range.lo, indent),
                    if range.inclusive { "..=" } else { ".." },
                    self.fmt_expr(&range.hi, indent),
                    self.fmt_expr(body, indent)
                )
            }
            ExprKind::AtCall { func, args } => {
                let a: Vec<String> = args.iter().map(|x| self.fmt_arg(x, indent)).collect();
                format!("{}({})", func.as_str(), a.join(", "))
            }
        }
    }
}

fn item_group(d: &Decl) -> u8 {
    match d {
        Decl::Use(_) => 1,
        Decl::Const(_) => 2,
        Decl::Enum(_) => 3,
        Decl::Cap(_) => 4,
        _ => 0,
    }
}

fn fmt_tparams(tps: &[TParam]) -> String {
    if tps.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = tps
        .iter()
        .map(|tp| match tp {
            TParam::Type { name, bounds, .. } => {
                if bounds.is_empty() {
                    name.name.clone()
                } else {
                    let bs: Vec<String> = bounds.iter().map(|p| p.dotted()).collect();
                    format!("{}: {}", name.name, bs.join(" + "))
                }
            }
            TParam::Const { name, ty, .. } => format!("const {}: {}", name.name, fmt_type(ty)),
            TParam::Ghost { name, ty, .. } => format!("ghost {}: {}", name.name, fmt_type(ty)),
        })
        .collect();
    format!("[{}]", parts.join(", "))
}

fn fmt_param(p: &Param) -> String {
    let mut s = String::new();
    if p.explicit_mode {
        s.push_str(p.mode.as_str());
        s.push(' ');
    }
    s.push_str(&p.name.name);
    if let Some(ty) = &p.ty {
        s.push_str(": ");
        s.push_str(&fmt_type(ty));
    }
    if let Some(w) = &p.where_clause {
        let mut diags = Vec::new();
        let f = Formatter {
            out: String::new(),
            indent: 0,
            diags: &mut diags,
        };
        s.push_str(" where ");
        s.push_str(&f.fmt_expr(w, 0));
    }
    s
}

fn fmt_ret_type(r: &RetType) -> String {
    let mut s = String::from("-> ");
    match r.mode {
        RetMode::Value => {}
        RetMode::Inout => s.push_str("inout "),
        RetMode::Cap => s.push_str("cap "),
    }
    let fmt_w = |w: &Expr| {
        let mut diags = Vec::new();
        let f = Formatter {
            out: String::new(),
            indent: 0,
            diags: &mut diags,
        };
        f.fmt_expr(w, 0)
    };
    if let Some(b) = &r.binder {
        match &r.ty {
            TypeExpr::ErrorUnion { ok, err, .. } => {
                s.push('(');
                s.push_str(&b.name);
                s.push_str(": ");
                s.push_str(&fmt_type(ok));
                if let Some(w) = &r.where_clause {
                    s.push_str(" where ");
                    s.push_str(&fmt_w(w));
                }
                s.push_str(") ! ");
                s.push_str(&fmt_type(err));
            }
            _ => {
                s.push('(');
                s.push_str(&b.name);
                s.push_str(": ");
                s.push_str(&fmt_type(&r.ty));
                if let Some(w) = &r.where_clause {
                    s.push_str(" where ");
                    s.push_str(&fmt_w(w));
                }
                s.push(')');
            }
        }
        if let Some(o) = &r.origin {
            s.push_str(" from ");
            s.push_str(&o.name);
        }
    } else {
        s.push_str(&fmt_type(&r.ty));
        if let Some(o) = &r.origin {
            s.push_str(" from ");
            s.push_str(&o.name);
        }
        if let Some(w) = &r.where_clause {
            s.push_str(" where ");
            s.push_str(&fmt_w(w));
        }
    }
    s
}

fn fmt_variant(v: &VariantDecl) -> String {
    match v {
        VariantDecl::Spread { path, .. } => format!("..{}", path.dotted()),
        VariantDecl::Variant { name, payload, .. } => match payload {
            Some(ty) => format!("{}({})", name.name, fmt_type(ty)),
            None => name.name.clone(),
        },
    }
}

pub fn fmt_type(ty: &TypeExpr) -> String {
    match ty {
        TypeExpr::ErrorUnion { ok, err, .. } => format!("{} ! {}", fmt_type(ok), fmt_type(err)),
        TypeExpr::Option { inner, .. } => format!("?{}", fmt_type(inner)),
        TypeExpr::Array { elem, len, .. } => {
            let mut diags = Vec::new();
            let f = Formatter {
                out: String::new(),
                indent: 0,
                diags: &mut diags,
            };
            format!("[{}; {}]", fmt_type(elem), f.fmt_expr(len, 0))
        }
        TypeExpr::Slice { elem, .. } => format!("[{}]", fmt_type(elem)),
        TypeExpr::Nom(n) => fmt_nom_type(n),
    }
}

fn fmt_nom_type(n: &NomType) -> String {
    if n.args.is_empty() {
        return n.path.dotted();
    }
    let mut diags = Vec::new();
    let f = Formatter {
        out: String::new(),
        indent: 0,
        diags: &mut diags,
    };
    let parts: Vec<String> = n
        .args
        .iter()
        .map(|a| match a {
            TypeArg::Type(t) => fmt_type(t),
            TypeArg::ConstExpr(e) => format!("({})", f.fmt_expr(e, 0)),
            TypeArg::IntLit(_, raw, _) | TypeArg::CharLit(_, raw, _) => raw.clone(),
            TypeArg::BoolLit(b, _) => {
                if *b {
                    "true".into()
                } else {
                    "false".into()
                }
            }
        })
        .collect();
    format!("{}[{}]", n.path.dotted(), parts.join(", "))
}

fn fmt_pattern(p: &Pattern) -> String {
    p.atoms
        .iter()
        .map(|a| match a {
            PatAtom::Wildcard(_) => "_".into(),
            PatAtom::Lit(l) => fmt_lit_pat(l),
            PatAtom::Range { lo, hi, .. } => format!("{}..={}", fmt_lit_pat(lo), fmt_lit_pat(hi)),
            PatAtom::DotVariant { name, payload, .. } => match payload {
                Some(inner) => format!(".{}({})", name.name, fmt_pattern(inner)),
                None => format!(".{}", name.name),
            },
            PatAtom::Path { path, .. } => path.dotted(),
            PatAtom::TupleVariant { path, payload, .. } => {
                format!("{}({})", path.dotted(), fmt_pattern(payload))
            }
            PatAtom::Struct { path, fields, .. } => {
                if fields.is_empty() {
                    return format!("{} {{}}", path.dotted());
                }
                let fs: Vec<String> = fields
                    .iter()
                    .map(|f| match &f.pat {
                        Some(p) => format!("{}: {}", f.name.name, fmt_pattern(p)),
                        None => f.name.name.clone(),
                    })
                    .collect();
                format!("{} {{ {} }}", path.dotted(), fs.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn fmt_lit_pat(l: &LitPat) -> String {
    match l {
        LitPat::Int(_, raw, _)
        | LitPat::Char(_, raw, _)
        | LitPat::Str(_, raw, _)
        | LitPat::ByteStr(_, raw, _) => raw.clone(),
        LitPat::Bool(b, _) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_final_return_and_is_idempotent() {
        let src = "pub fn add(a: u32, b: u32) -> u32 {\n    return a + b;\n}\n";
        let r1 = format_source(src, FileId(0), ParseOptions::default()).unwrap();
        assert!(r1.formatted.contains("    a + b\n}"));
        assert!(r1.diagnostics.is_empty());
        let r2 = format_source(&r1.formatted, FileId(0), ParseOptions::default()).unwrap();
        assert!(!r2.changed);
    }

    #[test]
    fn enforces_f070_70_line_limit() {
        let mut src = String::from("fn long_fn() {\n");
        for i in 0..72 {
            src.push_str(&format!("    let x{i}: u32 = {i};\n"));
        }
        src.push_str("}\n");
        let res = format_source(&src, FileId(0), ParseOptions::default()).unwrap();
        assert_eq!(res.diagnostics.len(), 1);
        assert_eq!(res.diagnostics[0].code, "F070");
    }
}
