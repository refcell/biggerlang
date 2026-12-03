use bl_ast::*;
use bl_diag::{Diagnostic, FileId, FixHint, Span};
use bl_lexer::{lex, parse_int_literal, unescape_bytes, unescape_str, Token, TokenKind};

/// Parsing options (std-mode enables `@trusted` and `@affine` without K001).
#[derive(Debug, Clone, Copy, Default)]
pub struct ParseOptions {
    pub is_std: bool,
}

/// Lex and parse a complete BiggerLang source file in strictly LL(1) forward pass.
pub fn parse_file(
    source: &str,
    file: FileId,
    opts: ParseOptions,
) -> Result<File, Diagnostic> {
    let tokens = lex(source, file)?;
    let mut parser = Parser::new(source, tokens, opts);
    parser.parse_file()
}

/// Lex and parse a BiggerLang fragment (items or statements — used for docs corpus checks).
pub fn parse_fragment(
    source: &str,
    file: FileId,
    opts: ParseOptions,
) -> Result<(), Diagnostic> {
    let tokens = lex(source, file)?;
    let mut parser = Parser::new(source, tokens, opts);
    parser.parse_fragment()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClauseCtx {
    None,
    Requires,
    Ensures,
    EnsuresErr,
    Decreases,
    LoopInvariant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContainerKind {
    File,
    Trait,
    Cap,
    Impl { is_trait_impl: bool },
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    opts: ParseOptions,
    depth: usize,
    loop_depth: usize,
    defer_depth: usize,
    fallible: bool,
    clause: ClauseCtx,
    assert_depth: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, tokens: Vec<Token>, opts: ParseOptions) -> Self {
        Self {
            source,
            tokens,
            pos: 0,
            opts,
            depth: 0,
            loop_depth: 0,
            defer_depth: 0,
            fallible: false,
            clause: ClauseCtx::None,
            assert_depth: 0,
        }
    }

    #[inline]
    fn tok(&self) -> Token {
        self.tokens[self.pos]
    }

    #[inline]
    fn kind(&self) -> TokenKind {
        self.tok().kind
    }

    #[inline]
    fn text(&self, tok: Token) -> &'a str {
        &self.source[tok.span.start as usize..tok.span.end as usize]
    }

    fn err(&self, code: &str, msg: impl Into<String>, span: Span) -> Diagnostic {
        if self.kind() == TokenKind::KwErr
            && self.clause == ClauseCtx::EnsuresErr
            && code == "P001"
        {
            return Diagnostic::new(
                "P031",
                self.tok().span,
                "use 'error' for the failure value in 'ensures err'",
            )
            .with_fix(FixHint::new("replace", "error").with_span(self.tok().span));
        }
        Diagnostic::new(code, span, msg)
    }

    fn take(&mut self) -> Result<Token, Diagnostic> {
        let t = self.tok();
        if matches!(t.kind, TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace) {
            self.depth += 1;
            if self.depth > 128 {
                return Err(self.err("P090", "nesting depth exceeds 128", t.span));
            }
        } else if matches!(t.kind, TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace) {
            self.depth = self.depth.saturating_sub(1);
        }
        if t.kind != TokenKind::Eof {
            self.pos += 1;
        }
        Ok(t)
    }

    fn enter_nested(&mut self, span: Span) -> Result<(), Diagnostic> {
        self.depth += 1;
        if self.depth > 128 {
            return Err(self.err("P090", "nesting depth exceeds 128", span));
        }
        Ok(())
    }

    fn leave_nested(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn accept(&mut self, kind: TokenKind) -> Result<Option<Token>, Diagnostic> {
        if self.kind() == kind {
            Ok(Some(self.take()?))
        } else {
            Ok(None)
        }
    }

    fn expect(&mut self, kind: TokenKind) -> Result<Token, Diagnostic> {
        if self.kind() == kind {
            self.take()
        } else {
            let found = if self.kind() == TokenKind::Eof {
                "end of input".to_string()
            } else {
                self.text(self.tok()).to_string()
            };
            Err(self.err(
                "P001",
                format!("expected '{}', found '{}'", kind.as_str(), found),
                self.tok().span,
            ))
        }
    }

    fn parse_ident(&mut self) -> Result<Ident, Diagnostic> {
        let tok = self.expect(TokenKind::Ident)?;
        let name = self.text(tok);
        let disallowed = match name {
            "result" => self.clause != ClauseCtx::Ensures,
            "error" => self.clause != ClauseCtx::EnsuresErr,
            "old" => {
                self.assert_depth > 0
                    || !matches!(
                        self.clause,
                        ClauseCtx::Ensures | ClauseCtx::EnsuresErr | ClauseCtx::LoopInvariant
                    )
            }
            _ => false,
        };
        if disallowed {
            return Err(self.err(
                "P001",
                format!("W4: contextual identifier '{name}' is not available here"),
                tok.span,
            ));
        }
        Ok(Ident::new(name, tok.span))
    }

    fn parse_list<T>(
        &mut self,
        starts: impl Fn(TokenKind) -> bool,
        mut parse_one: impl FnMut(&mut Self) -> Result<T, Diagnostic>,
        optional: bool,
    ) -> Result<Vec<T>, Diagnostic> {
        if optional && !starts(self.kind()) {
            return Ok(Vec::new());
        }
        let mut out = vec![parse_one(self)?];
        while self.accept(TokenKind::Comma)?.is_some() && starts(self.kind()) {
            out.push(parse_one(self)?);
        }
        Ok(out)
    }

    fn parse_file(&mut self) -> Result<File, Diagnostic> {
        let start = self.tok().span;
        let mut items = Vec::new();
        while self.kind() != TokenKind::Eof {
            items.push(self.parse_item()?);
        }
        let end = self.expect(TokenKind::Eof)?.span;
        Ok(File {
            items,
            span: start.merge(end),
        })
    }

    fn parse_fragment(&mut self) -> Result<(), Diagnostic> {
        if self.accept(TokenKind::KwGhost)?.is_some() {
            if matches!(self.kind(), TokenKind::KwLet | TokenKind::KwVar) {
                let _ = self.parse_binding(true)?;
                let _ = self.parse_stmts_until(TokenKind::Eof)?;
            } else {
                let _ = self.parse_fn_item(FnKind::Ghost, ContainerKind::File)?;
                while self.kind() != TokenKind::Eof {
                    let _ = self.parse_item()?;
                }
            }
        } else if is_item_start(self.kind()) {
            let _ = self.parse_file()?;
            return Ok(());
        } else if matches!(self.kind(), TokenKind::KwIf | TokenKind::KwMatch) {
            let first = self.parse_non_expr_stmt()?;
            let as_expr = match &first {
                Stmt::If {
                    cond,
                    then_block,
                    else_branch: Some(eb),
                    span,
                } => stmt_if_to_expr(cond, then_block, eb, *span),
                Stmt::Match {
                    scrutinee,
                    arms,
                    span,
                } => Some(Expr {
                    kind: ExprKind::Match {
                        scrutinee: Box::new(scrutinee.clone()),
                        arms: arms.clone(),
                    },
                    span: *span,
                }),
                _ => None,
            };
            if let Some(prefix) = as_expr {
                if is_expr_continuation(self.kind()) {
                    let e = self.parse_expr_with_prefix(true, Some(prefix))?;
                    let _ = self.finish_expr_stmt(e, TokenKind::Eof)?;
                }
            }
            let _ = self.parse_stmts_until(TokenKind::Eof)?;
        } else {
            let _ = self.parse_stmts_until(TokenKind::Eof)?;
        }
        self.expect(TokenKind::Eof)?;
        Ok(())
    }

    fn parse_item(&mut self) -> Result<Item, Diagnostic> {
        let start = self.tok().span;
        let mut attrs = Vec::new();
        while self.kind().is_attr() {
            let at = self.take()?;
            let kind = token_to_attr_kind(at.kind);
            let mut end = at.span;
            let args = if self.accept(TokenKind::LParen)?.is_some() {
                let list = self.parse_list(
                    |k| matches!(k, TokenKind::Ident | TokenKind::IntLit),
                    |p| p.parse_attr_arg(),
                    false,
                )?;
                end = self.expect(TokenKind::RParen)?.span;
                Some(list)
            } else {
                None
            };
            attrs.push(Attr {
                kind,
                args,
                span: at.span.merge(end),
            });
        }

        let pub_tok = self.accept(TokenKind::KwPub)?;
        let is_pub = pub_tok.is_some();

        let (decl, item_kind_tag) = match self.kind() {
            TokenKind::KwUse => {
                if let Some(pt) = pub_tok {
                    return Err(self.err("P001", "W3: use cannot be public", pt.span));
                }
                let kw = self.take()?;
                let path = self.parse_path()?;
                let semi = self.expect(TokenKind::Semi)?;
                (
                    Decl::Use(UseDecl {
                        path,
                        span: kw.span.merge(semi.span),
                    }),
                    "use",
                )
            }
            TokenKind::KwConst => {
                let kw = self.take()?;
                let name = self.parse_ident()?;
                self.expect(TokenKind::Colon)?;
                let ty = self.parse_type()?;
                self.expect(TokenKind::Eq)?;
                let value = self.parse_expr(true)?;
                let semi = self.expect(TokenKind::Semi)?;
                (
                    Decl::Const(ConstDecl {
                        name,
                        ty,
                        value,
                        span: kw.span.merge(semi.span),
                    }),
                    "const",
                )
            }
            TokenKind::KwType => {
                let kw = self.take()?;
                let name = self.parse_ident()?;
                let tparams = self.parse_tparams()?;
                self.expect(TokenKind::Eq)?;
                let ty = self.parse_type()?;
                let refinement = if self.accept(TokenKind::KwWhere)?.is_some() {
                    Some(self.parse_expr(true)?)
                } else {
                    None
                };
                let semi = self.expect(TokenKind::Semi)?;
                (
                    Decl::Type(TypeDecl {
                        name,
                        tparams,
                        ty,
                        refinement,
                        span: kw.span.merge(semi.span),
                    }),
                    "type",
                )
            }
            TokenKind::KwStruct | TokenKind::KwLinear | TokenKind::KwView => {
                let s = self.parse_struct_decl()?;
                let tag = match s.kind {
                    StructKind::Plain => "struct",
                    StructKind::Linear => "linear",
                    StructKind::View => "view",
                };
                (Decl::Struct(s), tag)
            }
            TokenKind::KwEnum => (Decl::Enum(self.parse_enum_decl()?), "enum"),
            TokenKind::KwTrait => (Decl::Trait(self.parse_trait_decl()?), "trait"),
            TokenKind::KwImpl => (Decl::Impl(self.parse_impl_decl()?), "impl"),
            TokenKind::KwCap => (Decl::Cap(self.parse_cap_decl()?), "cap"),
            TokenKind::KwFn => (
                Decl::Fn(self.parse_fn_item(FnKind::Normal, ContainerKind::File)?),
                "fn",
            ),
            TokenKind::KwLemma => (
                Decl::Lemma(self.parse_lemma_item(ContainerKind::File)?),
                "lemma",
            ),
            TokenKind::KwGhost => {
                let _ = self.take()?;
                (
                    Decl::Fn(self.parse_fn_item(FnKind::Ghost, ContainerKind::File)?),
                    "ghost fn",
                )
            }
            TokenKind::KwComptime => {
                let kw = self.take()?;
                if self.accept(TokenKind::KwAssert)?.is_some() {
                    let expr = self.parse_expr(true)?;
                    let semi = self.expect(TokenKind::Semi)?;
                    (
                        Decl::ComptimeAssert(ComptimeAssertDecl {
                            expr,
                            span: kw.span.merge(semi.span),
                        }),
                        "comptime assert",
                    )
                } else {
                    (
                        Decl::Fn(self.parse_fn_item(FnKind::Comptime, ContainerKind::File)?),
                        "comptime fn",
                    )
                }
            }
            _ => {
                return Err(self.err(
                    "P001",
                    format!(
                        "expected a top-level declaration, found '{}'",
                        self.text(self.tok())
                    ),
                    self.tok().span,
                ));
            }
        };

        for attr in &attrs {
            self.check_attribute(attr, item_kind_tag, &decl)?;
        }

        let end = decl_span(&decl);
        Ok(Item {
            attrs,
            is_pub,
            decl,
            span: start.merge(end),
        })
    }

    fn parse_attr_arg(&mut self) -> Result<AttrArg, Diagnostic> {
        if self.kind() == TokenKind::IntLit {
            let tok = self.take()?;
            let raw = self.text(tok).to_string();
            let val = parse_int_literal(&raw)
                .map_err(|e| self.err("L003", e, tok.span))?;
            Ok(AttrArg::Int(val, raw, tok.span))
        } else {
            Ok(AttrArg::Ident(self.parse_ident()?))
        }
    }

    fn check_attribute(
        &self,
        attr: &Attr,
        item_kind: &str,
        decl: &Decl,
    ) -> Result<(), Diagnostic> {
        if matches!(attr.kind, AttrKind::Trusted | AttrKind::Affine) && !self.opts.is_std {
            return Err(self.err(
                "K001",
                format!("{} is std-only", attr.kind.as_str()),
                attr.span,
            ));
        }
        let valid = match attr.kind {
            AttrKind::Derive => {
                matches!(item_kind, "struct" | "linear" | "view" | "enum")
                    && attr.args.as_ref().is_some_and(|args| {
                        !args.is_empty()
                            && args.iter().all(|a| {
                                matches!(
                                    a,
                                    AttrArg::Ident(id)
                                        if matches!(
                                            id.name.as_str(),
                                            "Eq" | "Ord" | "Hash" | "Debug"
                                        )
                                )
                            })
                    })
            }
            AttrKind::Fuel => {
                item_kind == "ghost fn"
                    && attr
                        .args
                        .as_ref()
                        .is_some_and(|a| a.len() == 1 && matches!(a[0], AttrArg::Int(..)))
            }
            AttrKind::Test => {
                item_kind == "fn"
                    && attr.args.is_none()
                    && matches!(
                        decl,
                        Decl::Fn(f) if f.params.iter().all(|p| p.mode == Mode::Cap)
                    )
            }
            AttrKind::Bits => {
                matches!(item_kind, "fn" | "ghost fn" | "comptime fn") && attr.args.is_none()
            }
            AttrKind::Trusted | AttrKind::Affine => attr.args.is_none(),
        };
        if !valid {
            return Err(self.err(
                "P001",
                format!(
                    "W3: invalid {} attachment or arguments",
                    attr.kind.as_str()
                ),
                attr.span,
            ));
        }
        Ok(())
    }

    fn parse_struct_decl(&mut self) -> Result<StructDecl, Diagnostic> {
        let first = self.take()?;
        let kind = match first.kind {
            TokenKind::KwLinear => {
                self.expect(TokenKind::KwStruct)?;
                StructKind::Linear
            }
            TokenKind::KwView => {
                self.expect(TokenKind::KwStruct)?;
                StructKind::View
            }
            _ => StructKind::Plain,
        };
        let name = self.parse_ident()?;
        let tparams = self.parse_tparams()?;
        self.expect(TokenKind::LBrace)?;
        let fields = self.parse_list(
            |k| matches!(k, TokenKind::KwPub | TokenKind::KwGhost | TokenKind::Ident),
            |p| p.parse_field_decl(),
            true,
        )?;
        let mut invariants = Vec::new();
        while self.accept(TokenKind::KwInvariant)?.is_some() {
            invariants.push(self.parse_expr(true)?);
            self.expect(TokenKind::Semi)?;
        }
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok(StructDecl {
            kind,
            name,
            tparams,
            fields,
            invariants,
            span: first.span.merge(end),
        })
    }

    fn parse_field_decl(&mut self) -> Result<FieldDecl, Diagnostic> {
        let start = self.tok().span;
        let is_pub = self.accept(TokenKind::KwPub)?.is_some();
        let is_ghost = self.accept(TokenKind::KwGhost)?.is_some();
        let name = self.parse_ident()?;
        self.expect(TokenKind::Colon)?;
        let ty = self.parse_type()?;
        let mut end = ty.span();
        let where_clause = if self.accept(TokenKind::KwWhere)?.is_some() {
            let pred = self.parse_expr(false)?;
            end = pred.span;
            Some(pred)
        } else {
            None
        };
        Ok(FieldDecl {
            is_pub,
            is_ghost,
            name,
            ty,
            where_clause,
            span: start.merge(end),
        })
    }

    fn parse_enum_decl(&mut self) -> Result<EnumDecl, Diagnostic> {
        let kw = self.expect(TokenKind::KwEnum)?;
        let name = self.parse_ident()?;
        let tparams = self.parse_tparams()?;
        self.expect(TokenKind::LBrace)?;
        let variants = self.parse_list(
            |k| matches!(k, TokenKind::Ident | TokenKind::DotDot),
            |p| p.parse_variant_decl(),
            true,
        )?;
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok(EnumDecl {
            name,
            tparams,
            variants,
            span: kw.span.merge(end),
        })
    }

    fn parse_variant_decl(&mut self) -> Result<VariantDecl, Diagnostic> {
        if let Some(dd) = self.accept(TokenKind::DotDot)? {
            let path = self.parse_path()?;
            let span = dd.span.merge(path.span);
            return Ok(VariantDecl::Spread { path, span });
        }
        let name = self.parse_ident()?;
        let mut end = name.span;
        let payload = if self.accept(TokenKind::LParen)?.is_some() {
            let ty = self.parse_type()?;
            end = self.expect(TokenKind::RParen)?.span;
            Some(ty)
        } else {
            None
        };
        let span = name.span.merge(end);
        Ok(VariantDecl::Variant {
            name,
            payload,
            span,
        })
    }

    fn parse_trait_decl(&mut self) -> Result<TraitDecl, Diagnostic> {
        let kw = self.expect(TokenKind::KwTrait)?;
        let name = self.parse_ident()?;
        self.expect(TokenKind::LBrace)?;
        let mut items = Vec::new();
        while self.kind() != TokenKind::RBrace {
            if self.accept(TokenKind::KwGhost)?.is_some() {
                items.push(TraitItem::Fn(
                    self.parse_fn_item(FnKind::Ghost, ContainerKind::Trait)?,
                ));
            } else if self.kind() == TokenKind::KwLemma {
                items.push(TraitItem::Lemma(
                    self.parse_lemma_item(ContainerKind::Trait)?,
                ));
            } else {
                items.push(TraitItem::Fn(
                    self.parse_fn_item(FnKind::Normal, ContainerKind::Trait)?,
                ));
            }
        }
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok(TraitDecl {
            name,
            items,
            span: kw.span.merge(end),
        })
    }

    fn parse_impl_decl(&mut self) -> Result<ImplDecl, Diagnostic> {
        let kw = self.expect(TokenKind::KwImpl)?;
        let tparams = self.parse_tparams()?;
        let head = self.parse_nom_type()?;
        let target = if self.accept(TokenKind::KwFor)?.is_some() {
            Some(self.parse_nom_type()?)
        } else {
            None
        };
        let is_trait_impl = target.is_some();
        self.expect(TokenKind::LBrace)?;
        let mut items = Vec::new();
        while self.kind() != TokenKind::RBrace {
            let item_start = self.tok().span;
            let pub_tok = self.accept(TokenKind::KwPub)?;
            if let Some(pt) = pub_tok {
                if is_trait_impl {
                    return Err(self.err(
                        "P001",
                        "W3: a trait impl item cannot be public",
                        pt.span,
                    ));
                }
            }
            let kind = if self.accept(TokenKind::KwGhost)?.is_some() {
                ImplItemKind::Fn(self.parse_fn_item(
                    FnKind::Ghost,
                    ContainerKind::Impl { is_trait_impl },
                )?)
            } else if self.kind() == TokenKind::KwLemma {
                ImplItemKind::Lemma(
                    self.parse_lemma_item(ContainerKind::Impl { is_trait_impl })?,
                )
            } else {
                ImplItemKind::Fn(self.parse_fn_item(
                    FnKind::Normal,
                    ContainerKind::Impl { is_trait_impl },
                )?)
            };
            let end = match &kind {
                ImplItemKind::Fn(f) => f.span,
                ImplItemKind::Lemma(l) => l.span,
            };
            items.push(ImplItem {
                is_pub: pub_tok.is_some(),
                kind,
                span: item_start.merge(end),
            });
        }
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok(ImplDecl {
            tparams,
            head,
            target,
            items,
            span: kw.span.merge(end),
        })
    }

    fn parse_cap_decl(&mut self) -> Result<CapDecl, Diagnostic> {
        let kw = self.expect(TokenKind::KwCap)?;
        let name = self.parse_ident()?;
        self.expect(TokenKind::LBrace)?;
        let fields = self.parse_list(
            |k| k == TokenKind::Ident,
            |p| {
                let fname = p.parse_ident()?;
                p.expect(TokenKind::Colon)?;
                let path = p.parse_path()?;
                let span = fname.span.merge(path.span);
                Ok(CapField {
                    name: fname,
                    path,
                    span,
                })
            },
            true,
        )?;
        let mut methods = Vec::new();
        while self.kind() != TokenKind::RBrace {
            methods.push(self.parse_fn_item(FnKind::Normal, ContainerKind::Cap)?);
        }
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok(CapDecl {
            name,
            fields,
            methods,
            span: kw.span.merge(end),
        })
    }

    fn parse_fn_item(
        &mut self,
        fn_kind: FnKind,
        container: ContainerKind,
    ) -> Result<FnDecl, Diagnostic> {
        let kw = self.expect(TokenKind::KwFn)?;
        let name = self.parse_ident()?;
        let tparams = self.parse_tparams()?;
        self.expect(TokenKind::LParen)?;
        let params = self.parse_list(
            |k| is_mode(k) || k == TokenKind::Ident,
            |p| p.parse_param(),
            true,
        )?;
        self.expect(TokenKind::RParen)?;
        for (idx, p) in params.iter().enumerate() {
            if p.ty.is_none() && (idx != 0 || p.name.name != "self") {
                return Err(self.err(
                    "P001",
                    "W1: only a leading self may omit its type",
                    p.name.span,
                ));
            }
        }
        let ret = if self.kind() == TokenKind::Arrow {
            Some(self.parse_ret_type(&params)?)
        } else {
            None
        };
        let prev_fallible = self.fallible;
        self.fallible = ret.as_ref().is_some_and(|r| r.ty.is_error_union());
        let clauses = self.parse_clauses(matches!(fn_kind, FnKind::Ghost))?;
        let (body, end) = if let Some(semi) = self.accept(TokenKind::Semi)? {
            if !matches!(container, ContainerKind::Trait | ContainerKind::Cap) {
                self.fallible = prev_fallible;
                return Err(self.err(
                    "P001",
                    "W3: bodiless signatures are allowed only in trait and cap",
                    semi.span,
                ));
            }
            (None, semi.span)
        } else {
            if matches!(container, ContainerKind::Trait) {
                self.fallible = prev_fallible;
                return Err(self.err(
                    "P001",
                    "W3: a trait item must be a bodiless signature",
                    self.tok().span,
                ));
            }
            let b = self.parse_block()?;
            let s = b.span;
            (Some(b), s)
        };
        let is_fallible = self.fallible;
        self.fallible = prev_fallible;

        // Compute default failure frames (§6.1, G2-#2).
        let mut err_roots = Vec::new();
        for c in &clauses {
            if c.kind == ClauseKind::EnsuresErr {
                collect_free_roots_outside_old(&c.expr, &mut err_roots);
            }
        }
        let mut default_failure_frames = Vec::new();
        if is_fallible {
            for p in &params {
                if p.mode == Mode::Inout && !err_roots.contains(&p.name.name) {
                    default_failure_frames.push(p.name.clone());
                }
            }
        }

        Ok(FnDecl {
            kind: fn_kind,
            name,
            tparams,
            params,
            ret,
            clauses,
            default_failure_frames,
            body,
            span: kw.span.merge(end),
        })
    }

    fn parse_lemma_item(&mut self, container: ContainerKind) -> Result<LemmaDecl, Diagnostic> {
        let kw = self.expect(TokenKind::KwLemma)?;
        let name = self.parse_ident()?;
        let tparams = self.parse_tparams()?;
        self.expect(TokenKind::LParen)?;
        let params = self.parse_list(
            |k| is_mode(k) || k == TokenKind::Ident,
            |p| p.parse_param(),
            true,
        )?;
        self.expect(TokenKind::RParen)?;
        for (idx, p) in params.iter().enumerate() {
            if p.ty.is_none() && (idx != 0 || p.name.name != "self") {
                return Err(self.err(
                    "P001",
                    "W1: only a leading self may omit its type",
                    p.name.span,
                ));
            }
        }
        let prev_fallible = self.fallible;
        self.fallible = false;
        let clauses = self.parse_clauses(true)?;
        let (body, end) = if let Some(semi) = self.accept(TokenKind::Semi)? {
            if !matches!(container, ContainerKind::Trait | ContainerKind::Cap) {
                self.fallible = prev_fallible;
                return Err(self.err(
                    "P001",
                    "W3: bodiless signatures are allowed only in trait and cap",
                    semi.span,
                ));
            }
            (None, semi.span)
        } else {
            if matches!(container, ContainerKind::Trait) {
                self.fallible = prev_fallible;
                return Err(self.err(
                    "P001",
                    "W3: a trait item must be a bodiless signature",
                    self.tok().span,
                ));
            }
            let b = self.parse_block()?;
            let s = b.span;
            (Some(b), s)
        };
        self.fallible = prev_fallible;

        Ok(LemmaDecl {
            name,
            tparams,
            params,
            clauses,
            body,
            span: kw.span.merge(end),
        })
    }

    fn parse_clauses(&mut self, allow_decreases: bool) -> Result<Vec<Clause>, Diagnostic> {
        let mut clauses = Vec::new();
        let mut last_rank: i8 = -1;
        while matches!(
            self.kind(),
            TokenKind::KwRequires | TokenKind::KwEnsures | TokenKind::KwDecreases
        ) {
            let kw = self.take()?;
            let (kind, ctx, rank) = match kw.kind {
                TokenKind::KwRequires => (ClauseKind::Requires, ClauseCtx::Requires, 0),
                TokenKind::KwEnsures => {
                    if self.accept(TokenKind::KwErr)?.is_some() {
                        if !self.fallible {
                            return Err(self.err(
                                "P001",
                                "W4: ensures err requires a T ! E return type",
                                kw.span,
                            ));
                        }
                        (ClauseKind::EnsuresErr, ClauseCtx::EnsuresErr, 2)
                    } else {
                        (ClauseKind::Ensures, ClauseCtx::Ensures, 1)
                    }
                }
                TokenKind::KwDecreases => {
                    if !allow_decreases {
                        return Err(self.err(
                            "P001",
                            "W2: function decreases is allowed only on ghost fn and lemma",
                            kw.span,
                        ));
                    }
                    (ClauseKind::Decreases, ClauseCtx::Decreases, 3)
                }
                _ => unreachable!(),
            };
            if rank < last_rank || (last_rank == 3 && rank == 3) {
                return Err(self.err(
                    "P001",
                    "W2: function clauses are out of order or repeated",
                    kw.span,
                ));
            }
            last_rank = rank;
            let saved = self.clause;
            self.clause = ctx;
            let expr = self.parse_expr(false);
            self.clause = saved;
            let expr = expr?;
            let span = kw.span.merge(expr.span);
            clauses.push(Clause { kind, expr, span });
        }
        Ok(clauses)
    }

    fn parse_tparams(&mut self) -> Result<Vec<TParam>, Diagnostic> {
        if self.accept(TokenKind::LBracket)?.is_none() {
            return Ok(Vec::new());
        }
        let params = self.parse_list(
            |k| matches!(k, TokenKind::KwConst | TokenKind::KwGhost | TokenKind::Ident),
            |p| p.parse_tparam(),
            false,
        )?;
        self.expect(TokenKind::RBracket)?;
        Ok(params)
    }

    fn parse_tparam(&mut self) -> Result<TParam, Diagnostic> {
        if let Some(kw) = self.accept(TokenKind::KwConst)? {
            let name = self.parse_ident()?;
            self.expect(TokenKind::Colon)?;
            let ty = self.parse_type()?;
            let span = kw.span.merge(ty.span());
            return Ok(TParam::Const { name, ty, span });
        }
        if let Some(kw) = self.accept(TokenKind::KwGhost)? {
            let name = self.parse_ident()?;
            self.expect(TokenKind::Colon)?;
            let ty = self.parse_type()?;
            let span = kw.span.merge(ty.span());
            return Ok(TParam::Ghost { name, ty, span });
        }
        let name = self.parse_ident()?;
        let mut end = name.span;
        let mut bounds = Vec::new();
        if self.accept(TokenKind::Colon)?.is_some() {
            let first = self.parse_path()?;
            end = first.span;
            bounds.push(first);
            while self.accept(TokenKind::Plus)?.is_some() {
                let b = self.parse_path()?;
                end = b.span;
                bounds.push(b);
            }
        }
        let span = name.span.merge(end);
        Ok(TParam::Type { name, bounds, span })
    }

    fn parse_param(&mut self) -> Result<Param, Diagnostic> {
        let start = self.tok().span;
        let (mode, explicit_mode) = if is_mode(self.kind()) {
            (token_to_mode(self.take()?.kind), true)
        } else {
            (Mode::In, false)
        };
        let name = self.parse_ident()?;
        let mut end = name.span;
        let ty = if self.accept(TokenKind::Colon)?.is_some() {
            let t = self.parse_type()?;
            end = t.span();
            Some(t)
        } else {
            None
        };
        let where_clause = if self.accept(TokenKind::KwWhere)?.is_some() {
            let pred = self.parse_expr(false)?;
            end = pred.span;
            Some(pred)
        } else {
            None
        };
        Ok(Param {
            mode,
            explicit_mode,
            name,
            ty,
            where_clause,
            span: start.merge(end),
        })
    }

    fn parse_ret_type(&mut self, params: &[Param]) -> Result<RetType, Diagnostic> {
        let arrow = self.expect(TokenKind::Arrow)?;
        let mode = match self.kind() {
            TokenKind::KwInout => {
                self.take()?;
                RetMode::Inout
            }
            TokenKind::KwCap => {
                self.take()?;
                RetMode::Cap
            }
            _ => RetMode::Value,
        };
        let (binder, ty, mut end, mut where_clause) =
            if self.accept(TokenKind::LParen)?.is_some() {
                let b = self.parse_ident()?;
                self.expect(TokenKind::Colon)?;
                let inner_ty = self.parse_type()?;
                let wc = if self.accept(TokenKind::KwWhere)?.is_some() {
                    Some(self.parse_expr(false)?)
                } else {
                    None
                };
                let mut e = self.expect(TokenKind::RParen)?.span;
                let full_ty = if self.accept(TokenKind::Bang)?.is_some() {
                    let err_ty = self.parse_type_term()?;
                    e = err_ty.span();
                    let span = inner_ty.span().merge(e);
                    TypeExpr::ErrorUnion {
                        ok: Box::new(inner_ty),
                        err: Box::new(err_ty),
                        span,
                    }
                } else {
                    inner_ty
                };
                (Some(b), full_ty, e, wc)
            } else {
                let t = self.parse_type()?;
                let e = t.span();
                (None, t, e, None)
            };
        let origin = if self.accept(TokenKind::KwFrom)?.is_some() {
            let id = self.parse_ident()?;
            if !params.iter().any(|p| p.name.name == id.name) {
                return Err(self.err(
                    "P001",
                    format!("return origin '{}' must name a parameter", id.name),
                    id.span,
                ));
            }
            end = id.span;
            Some(id)
        } else {
            None
        };
        if where_clause.is_none() && self.accept(TokenKind::KwWhere)?.is_some() {
            let pred = self.parse_expr(false)?;
            end = pred.span;
            where_clause = Some(pred);
        }
        Ok(RetType {
            mode,
            binder,
            ty,
            origin,
            where_clause,
            span: arrow.span.merge(end),
        })
    }

    fn parse_path(&mut self) -> Result<Path, Diagnostic> {
        let first = self.parse_ident()?;
        let start = first.span;
        let mut end = start;
        let mut segments = vec![first];
        while self.accept(TokenKind::Dot)?.is_some() {
            let seg = self.parse_ident()?;
            end = seg.span;
            segments.push(seg);
        }
        Ok(Path {
            segments,
            span: start.merge(end),
        })
    }

    fn parse_type(&mut self) -> Result<TypeExpr, Diagnostic> {
        let left = self.parse_type_term()?;
        if self.accept(TokenKind::Bang)?.is_some() {
            let right = self.parse_type_term()?;
            let span = left.span().merge(right.span());
            return Ok(TypeExpr::ErrorUnion {
                ok: Box::new(left),
                err: Box::new(right),
                span,
            });
        }
        Ok(left)
    }

    fn parse_type_term(&mut self) -> Result<TypeExpr, Diagnostic> {
        if let Some(q) = self.accept(TokenKind::Question)? {
            self.enter_nested(q.span)?;
            let inner = self.parse_type_term();
            self.leave_nested();
            let inner = inner?;
            let span = q.span.merge(inner.span());
            return Ok(TypeExpr::Option {
                inner: Box::new(inner),
                span,
            });
        }
        if let Some(lb) = self.accept(TokenKind::LBracket)? {
            let elem = self.parse_type()?;
            if self.accept(TokenKind::Semi)?.is_some() {
                let len = self.parse_expr(true)?;
                let rb = self.expect(TokenKind::RBracket)?;
                return Ok(TypeExpr::Array {
                    elem: Box::new(elem),
                    len: Box::new(len),
                    span: lb.span.merge(rb.span),
                });
            }
            let rb = self.expect(TokenKind::RBracket)?;
            return Ok(TypeExpr::Slice {
                elem: Box::new(elem),
                span: lb.span.merge(rb.span),
            });
        }
        Ok(TypeExpr::Nom(self.parse_nom_type()?))
    }

    fn parse_nom_type(&mut self) -> Result<NomType, Diagnostic> {
        let path = self.parse_path()?;
        let mut end = path.span;
        let args = if self.accept(TokenKind::LBracket)?.is_some() {
            let list = self.parse_list(is_type_arg_start, |p| p.parse_type_arg(), false)?;
            end = self.expect(TokenKind::RBracket)?.span;
            list
        } else {
            Vec::new()
        };
        let span = path.span.merge(end);
        Ok(NomType { path, args, span })
    }

    fn parse_type_arg(&mut self) -> Result<TypeArg, Diagnostic> {
        if self.kind() == TokenKind::Ident {
            let nom = self.parse_nom_type()?;
            if nom.args.is_empty() && is_type_arg_binop(self.kind()) {
                let prefix = path_to_expr(&nom.path);
                let e = self.parse_expr_with_prefix(false, Some(prefix))?;
                return Ok(TypeArg::ConstExpr(e));
            }
            return Ok(TypeArg::Type(TypeExpr::Nom(nom)));
        }
        if is_type_start(self.kind()) {
            return Ok(TypeArg::Type(self.parse_type()?));
        }
        if self.accept(TokenKind::LParen)?.is_some() {
            let e = self.parse_expr(true)?;
            self.expect(TokenKind::RParen)?;
            return Ok(TypeArg::ConstExpr(e));
        }
        match self.kind() {
            TokenKind::IntLit => {
                let t = self.take()?;
                let raw = self.text(t).to_string();
                let v = parse_int_literal(&raw)
                    .map_err(|e| self.err("L003", e, t.span))?;
                if is_type_arg_binop(self.kind()) {
                    let prefix = Expr {
                        kind: ExprKind::Lit(Literal::Int(v, raw)),
                        span: t.span,
                    };
                    let e = self.parse_expr_with_prefix(false, Some(prefix))?;
                    return Ok(TypeArg::ConstExpr(e));
                }
                Ok(TypeArg::IntLit(v as i128, raw, t.span))
            }
            TokenKind::CharLit => {
                let t = self.take()?;
                let raw = self.text(t).to_string();
                let s = unescape_str(&raw).map_err(|e| self.err("L001", e, t.span))?;
                let cp = s.chars().next().unwrap_or('\0') as u32;
                Ok(TypeArg::CharLit(cp, raw, t.span))
            }
            TokenKind::KwTrue => {
                let t = self.take()?;
                Ok(TypeArg::BoolLit(true, t.span))
            }
            TokenKind::KwFalse => {
                let t = self.take()?;
                Ok(TypeArg::BoolLit(false, t.span))
            }
            TokenKind::Minus => {
                let m = self.take()?;
                let t = self.expect(TokenKind::IntLit)?;
                let raw = format!("-{}", self.text(t));
                let v = parse_int_literal(self.text(t))
                    .map_err(|e| self.err("L003", e, t.span))?;
                Ok(TypeArg::IntLit(-(v as i128), raw, m.span.merge(t.span)))
            }
            _ => Err(self.err(
                "P001",
                format!("expected type or const argument, found '{}'", self.text(self.tok())),
                self.tok().span,
            )),
        }
    }

    fn parse_expr(&mut self, structs: bool) -> Result<Expr, Diagnostic> {
        self.parse_expr_with_prefix(structs, None)
    }

    fn parse_expr_with_prefix(
        &mut self,
        structs: bool,
        prefix: Option<Expr>,
    ) -> Result<Expr, Diagnostic> {
        let left = self.parse_logic(structs, prefix)?;
        if let Some(op_tok) = self.accept(TokenKind::Imply)? {
            self.enter_nested(op_tok.span)?;
            let right = self.parse_expr(structs);
            self.leave_nested();
            let right = right?;
            let span = left.span.merge(right.span);
            return Ok(Expr {
                kind: ExprKind::Binary {
                    op: BinOp::Imply,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            });
        }
        Ok(left)
    }

    fn parse_logic(&mut self, structs: bool, prefix: Option<Expr>) -> Result<Expr, Diagnostic> {
        let mut left = self.parse_cmp(structs, prefix)?;
        if matches!(self.kind(), TokenKind::AndAnd | TokenKind::OrOr) {
            let k = self.kind();
            let op = if k == TokenKind::AndAnd {
                BinOp::And
            } else {
                BinOp::Or
            };
            while self.kind() == k {
                self.take()?;
                let right = self.parse_cmp(structs, None)?;
                let span = left.span.merge(right.span);
                left = Expr {
                    kind: ExprKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                    span,
                };
            }
            if matches!(self.kind(), TokenKind::AndAnd | TokenKind::OrOr) {
                return Err(self.err(
                    "P012",
                    "cannot mix '&&' and '||' without parentheses",
                    self.tok().span,
                ));
            }
        }
        Ok(left)
    }

    fn parse_cmp(&mut self, structs: bool, prefix: Option<Expr>) -> Result<Expr, Diagnostic> {
        let mut left = self.parse_binary(structs, prefix)?;
        if let Some(op) = token_to_cmp_op(self.kind()) {
            self.take()?;
            let right = self.parse_binary(structs, None)?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            };
            if token_to_cmp_op(self.kind()).is_some() {
                return Err(self.err(
                    "P013",
                    "comparisons cannot be chained without parentheses",
                    self.tok().span,
                ));
            }
        }
        Ok(left)
    }

    fn parse_binary(&mut self, structs: bool, prefix: Option<Expr>) -> Result<Expr, Diagnostic> {
        let mut left = match prefix {
            Some(p) => self.parse_postfix(structs, Some(p))?,
            None => self.parse_unary(structs)?,
        };
        if let Some(bit_op) = token_to_bit_op(self.kind()) {
            let k = self.kind();
            while self.kind() == k {
                self.take()?;
                let right = self.parse_unary(structs)?;
                let span = left.span.merge(right.span);
                left = Expr {
                    kind: ExprKind::Binary {
                        op: bit_op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                    span,
                };
            }
        } else if let Some(shift_op) = token_to_shift_op(self.kind()) {
            self.take()?;
            let right = self.parse_unary(structs)?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    op: shift_op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            };
        } else {
            left = self.parse_multiply(left, structs)?;
            while let Some(add_op) = token_to_add_op(self.kind()) {
                self.take()?;
                let r0 = self.parse_unary(structs)?;
                let right = self.parse_multiply(r0, structs)?;
                let span = left.span.merge(right.span);
                left = Expr {
                    kind: ExprKind::Binary {
                        op: add_op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                    span,
                };
            }
        }

        if token_to_bit_op(self.kind()).is_some()
            || token_to_shift_op(self.kind()).is_some()
            || token_to_mul_op(self.kind()).is_some()
            || token_to_add_op(self.kind()).is_some()
        {
            return Err(self.err(
                "P014",
                "cannot mix binary operator families or chain shifts without parentheses",
                self.tok().span,
            ));
        }
        Ok(left)
    }

    fn parse_multiply(&mut self, mut left: Expr, structs: bool) -> Result<Expr, Diagnostic> {
        while let Some(mul_op) = token_to_mul_op(self.kind()) {
            self.take()?;
            let right = self.parse_unary(structs)?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    op: mul_op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self, structs: bool) -> Result<Expr, Diagnostic> {
        let op = match self.kind() {
            TokenKind::Minus => Some(UnaryOp::Neg),
            TokenKind::Bang => Some(UnaryOp::Not),
            TokenKind::Tilde => Some(UnaryOp::BitNot),
            TokenKind::KwTry => Some(UnaryOp::Try),
            TokenKind::KwCopy => Some(UnaryOp::Copy),
            _ => None,
        };
        if let Some(op) = op {
            let tok = self.take()?;
            if op == UnaryOp::Try && !self.fallible {
                return Err(self.err(
                    "P001",
                    "W4: try requires a T ! E return type",
                    tok.span,
                ));
            }
            self.enter_nested(tok.span)?;
            let operand = self.parse_unary(structs);
            self.leave_nested();
            let operand = operand?;
            let span = tok.span.merge(operand.span);
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op,
                    expr: Box::new(operand),
                },
                span,
            });
        }
        self.parse_postfix(structs, None)
    }

    fn parse_postfix(&mut self, structs: bool, prefix: Option<Expr>) -> Result<Expr, Diagnostic> {
        let mut left = match prefix {
            Some(p) => p,
            None => self.parse_primary()?,
        };
        while matches!(
            self.kind(),
            TokenKind::Dot | TokenKind::LParen | TokenKind::LBracket
        ) {
            if self.accept(TokenKind::Dot)?.is_some() {
                let field = self.parse_ident()?;
                let span = left.span.merge(field.span);
                left = Expr {
                    kind: ExprKind::Field {
                        base: Box::new(left),
                        field,
                    },
                    span,
                };
            } else if self.kind() == TokenKind::LParen {
                let (args, end) = self.parse_args()?;
                let span = left.span.merge(end);
                left = Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(left),
                        args,
                    },
                    span,
                };
            } else {
                let lb = self.expect(TokenKind::LBracket)?;
                let args = self.parse_list(
                    |k| is_expr_start(k) || k == TokenKind::DotDot,
                    |p| p.parse_index_arg(),
                    false,
                )?;
                let has_open_range = args.iter().any(|a| {
                    matches!(
                        a,
                        IndexArg::Range { lo: None, .. } | IndexArg::Range { hi: None, .. }
                    )
                });
                if args.len() != 1 && has_open_range {
                    return Err(self.err(
                        "P001",
                        "W5: an open range must be the sole index argument",
                        lb.span,
                    ));
                }
                let rb = self.expect(TokenKind::RBracket)?;
                let span = left.span.merge(rb.span);
                left = Expr {
                    kind: ExprKind::Bracket {
                        base: Box::new(left),
                        args,
                    },
                    span,
                };
            }
        }

        if structs && self.kind() == TokenKind::LBrace {
            let head_valid = match &left.kind {
                ExprKind::Bracket { base, .. } => is_path_expr(base),
                _ => is_path_expr(&left),
            };
            if !head_valid {
                return Err(self.err(
                    "P001",
                    "W1: a struct literal requires a path with at most one bracket suffix",
                    self.tok().span,
                ));
            }
            self.take()?;
            let fields = self.parse_list(
                |k| k == TokenKind::Ident,
                |p| p.parse_field_init(),
                true,
            )?;
            let rb = self.expect(TokenKind::RBrace)?;
            let span = left.span.merge(rb.span);
            left = Expr {
                kind: ExprKind::StructLit {
                    head: Box::new(left),
                    fields,
                },
                span,
            };
        }
        Ok(left)
    }

    fn parse_args(&mut self) -> Result<(Vec<Arg>, Span), Diagnostic> {
        self.expect(TokenKind::LParen)?;
        let args = self.parse_list(
            |k| is_mode(k) || is_expr_start(k),
            |p| p.parse_arg(),
            true,
        )?;
        let end = self.expect(TokenKind::RParen)?.span;
        Ok((args, end))
    }

    fn parse_arg(&mut self) -> Result<Arg, Diagnostic> {
        let start = self.tok().span;
        let (mode, explicit_mode) = if is_mode(self.kind()) {
            (token_to_mode(self.take()?.kind), true)
        } else {
            (Mode::In, false)
        };
        let expr = self.parse_expr(true)?;
        if mode == Mode::Cap && !is_path_expr(&expr) {
            return Err(self.err(
                "P001",
                "W1: a cap argument must be a path",
                expr.span,
            ));
        }
        let span = start.merge(expr.span);
        Ok(Arg {
            mode,
            explicit_mode,
            expr,
            span,
        })
    }

    fn parse_field_init(&mut self) -> Result<FieldInit, Diagnostic> {
        let name = self.parse_ident()?;
        let mut end = name.span;
        let value = if self.accept(TokenKind::Colon)?.is_some() {
            let e = self.parse_expr(true)?;
            end = e.span;
            Some(e)
        } else {
            None
        };
        let span = name.span.merge(end);
        Ok(FieldInit { name, value, span })
    }

    fn parse_index_arg(&mut self) -> Result<IndexArg, Diagnostic> {
        if let Some(dd) = self.accept(TokenKind::DotDot)? {
            if is_expr_start(self.kind()) {
                let hi = self.parse_expr(true)?;
                let span = dd.span.merge(hi.span);
                return Ok(IndexArg::Range {
                    lo: None,
                    hi: Some(Box::new(hi)),
                    inclusive: false,
                    span,
                });
            }
            return Ok(IndexArg::Range {
                lo: None,
                hi: None,
                inclusive: false,
                span: dd.span,
            });
        }
        let lo = self.parse_expr(true)?;
        if let Some(dd) = self.accept(TokenKind::DotDot)? {
            if is_expr_start(self.kind()) {
                let hi = self.parse_expr(true)?;
                let span = lo.span.merge(hi.span);
                return Ok(IndexArg::Range {
                    lo: Some(Box::new(lo)),
                    hi: Some(Box::new(hi)),
                    inclusive: false,
                    span,
                });
            }
            let span = lo.span.merge(dd.span);
            return Ok(IndexArg::Range {
                lo: Some(Box::new(lo)),
                hi: None,
                inclusive: false,
                span,
            });
        }
        if self.accept(TokenKind::DotDotEq)?.is_some() {
            let hi = self.parse_expr(true)?;
            let span = lo.span.merge(hi.span);
            return Ok(IndexArg::Range {
                lo: Some(Box::new(lo)),
                hi: Some(Box::new(hi)),
                inclusive: true,
                span,
            });
        }
        Ok(IndexArg::Expr(lo))
    }

    fn parse_primary(&mut self) -> Result<Expr, Diagnostic> {
        let tok = self.tok();
        match tok.kind {
            TokenKind::IntLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let v = parse_int_literal(&raw).map_err(|e| self.err("L003", e, tok.span))?;
                Ok(Expr {
                    kind: ExprKind::Lit(Literal::Int(v, raw)),
                    span: tok.span,
                })
            }
            TokenKind::FloatLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let clean: String = raw.chars().filter(|&c| c != '_').collect();
                let v = clean
                    .parse::<f64>()
                    .map_err(|e| self.err("L003", e.to_string(), tok.span))?;
                Ok(Expr {
                    kind: ExprKind::Lit(Literal::Float(v, raw)),
                    span: tok.span,
                })
            }
            TokenKind::CharLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let s = unescape_str(&raw).map_err(|e| self.err("L001", e, tok.span))?;
                let cp = s.chars().next().unwrap_or('\0') as u32;
                Ok(Expr {
                    kind: ExprKind::Lit(Literal::Char(cp, raw)),
                    span: tok.span,
                })
            }
            TokenKind::StrLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let s = unescape_str(&raw).map_err(|e| self.err("L001", e, tok.span))?;
                Ok(Expr {
                    kind: ExprKind::Lit(Literal::Str(s, raw)),
                    span: tok.span,
                })
            }
            TokenKind::ByteStrLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let b = unescape_bytes(&raw).map_err(|e| self.err("L001", e, tok.span))?;
                Ok(Expr {
                    kind: ExprKind::Lit(Literal::ByteStr(b, raw)),
                    span: tok.span,
                })
            }
            TokenKind::KwTrue => {
                self.take()?;
                Ok(Expr {
                    kind: ExprKind::Lit(Literal::Bool(true)),
                    span: tok.span,
                })
            }
            TokenKind::KwFalse => {
                self.take()?;
                Ok(Expr {
                    kind: ExprKind::Lit(Literal::Bool(false)),
                    span: tok.span,
                })
            }
            TokenKind::Ident => {
                let id = self.parse_ident()?;
                let span = id.span;
                Ok(Expr {
                    kind: ExprKind::Ident(id),
                    span,
                })
            }
            TokenKind::Dot => {
                self.take()?;
                let id = self.parse_ident()?;
                let span = tok.span.merge(id.span);
                Ok(Expr {
                    kind: ExprKind::DotIdent(id),
                    span,
                })
            }
            TokenKind::LParen => {
                self.take()?;
                let inner = self.parse_expr(true)?;
                let rp = self.expect(TokenKind::RParen)?;
                Ok(Expr {
                    kind: ExprKind::Paren(Box::new(inner)),
                    span: tok.span.merge(rp.span),
                })
            }
            TokenKind::LBracket => self.parse_array_lit(),
            TokenKind::KwIf => self.parse_if_expr(),
            TokenKind::KwMatch => self.parse_match_expr(),
            TokenKind::KwForall | TokenKind::KwExists => self.parse_quant(),
            k if k.is_reducer() => self.parse_reduce(),
            k if k.is_at_fn() => {
                self.take()?;
                let func = token_to_at_fn(k);
                let (args, end) = self.parse_args()?;
                Ok(Expr {
                    kind: ExprKind::AtCall { func, args },
                    span: tok.span.merge(end),
                })
            }
            _ => Err(self.err(
                "P001",
                format!("expected expression, found '{}'", self.text(tok)),
                tok.span,
            )),
        }
    }

    fn parse_array_lit(&mut self) -> Result<Expr, Diagnostic> {
        let lb = self.expect(TokenKind::LBracket)?;
        if let Some(rb) = self.accept(TokenKind::RBracket)? {
            return Ok(Expr {
                kind: ExprKind::ArrayList(Vec::new()),
                span: lb.span.merge(rb.span),
            });
        }
        let first = self.parse_expr(true)?;
        if self.accept(TokenKind::Semi)?.is_some() {
            let len = self.parse_expr(true)?;
            let rb = self.expect(TokenKind::RBracket)?;
            return Ok(Expr {
                kind: ExprKind::ArrayRepeat {
                    elem: Box::new(first),
                    len: Box::new(len),
                },
                span: lb.span.merge(rb.span),
            });
        }
        let mut elems = vec![first];
        while self.accept(TokenKind::Comma)?.is_some() && is_expr_start(self.kind()) {
            elems.push(self.parse_expr(true)?);
        }
        let rb = self.expect(TokenKind::RBracket)?;
        Ok(Expr {
            kind: ExprKind::ArrayList(elems),
            span: lb.span.merge(rb.span),
        })
    }

    fn parse_if_expr(&mut self) -> Result<Expr, Diagnostic> {
        let kw = self.expect(TokenKind::KwIf)?;
        let cond = self.parse_expr(false)?;
        let then_block = self.parse_block()?;
        self.expect(TokenKind::KwElse)?;
        let (else_branch, end) = if self.kind() == TokenKind::KwIf {
            let e = self.parse_if_expr()?;
            let s = e.span;
            (ElseBranch::If(e), s)
        } else {
            let b = self.parse_block()?;
            let s = b.span;
            (ElseBranch::Block(b), s)
        };
        Ok(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_branch: Box::new(else_branch),
            },
            span: kw.span.merge(end),
        })
    }

    fn parse_match_expr(&mut self) -> Result<Expr, Diagnostic> {
        let kw = self.expect(TokenKind::KwMatch)?;
        let scrutinee = self.parse_expr(false)?;
        self.expect(TokenKind::LBrace)?;
        let arms = self.parse_match_arms()?;
        let rb = self.expect(TokenKind::RBrace)?;
        Ok(Expr {
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: kw.span.merge(rb.span),
        })
    }

    fn parse_match_arms(&mut self) -> Result<Vec<MatchArm>, Diagnostic> {
        let mut arms = Vec::new();
        while self.kind() != TokenKind::RBrace {
            let pattern = self.parse_pattern()?;
            let start = pattern.span;
            let guard = if self.accept(TokenKind::KwIf)?.is_some() {
                Some(self.parse_expr(false)?)
            } else {
                None
            };
            self.expect(TokenKind::FatArrow)?;
            let (body, end, need_comma) = if self.kind() == TokenKind::LBrace {
                let b = self.parse_block()?;
                let s = b.span;
                (ArmBody::Block(b), s, false)
            } else if is_jump(self.kind()) {
                let j = self.parse_jump()?;
                let s = jump_span(&j);
                (ArmBody::Jump(j), s, true)
            } else {
                let e = self.parse_expr(true)?;
                let s = e.span;
                (ArmBody::Expr(e), s, true)
            };
            arms.push(MatchArm {
                pattern,
                guard,
                body,
                span: start.merge(end),
            });
            if need_comma {
                if self.accept(TokenKind::Comma)?.is_none() {
                    break;
                }
            } else {
                let _ = self.accept(TokenKind::Comma)?;
            }
        }
        Ok(arms)
    }

    fn parse_jump(&mut self) -> Result<JumpStmt, Diagnostic> {
        let kw = self.take()?;
        match kw.kind {
            TokenKind::KwReturn => {
                self.check_defer_jump(kw.span)?;
                if is_expr_start(self.kind()) {
                    let e = self.parse_expr(true)?;
                    let s = kw.span.merge(e.span);
                    Ok(JumpStmt::Return(Some(e), s))
                } else {
                    Ok(JumpStmt::Return(None, kw.span))
                }
            }
            TokenKind::KwFail => {
                self.check_defer_jump(kw.span)?;
                if !self.fallible {
                    return Err(self.err(
                        "P001",
                        "W4: fail requires a T ! E return type",
                        kw.span,
                    ));
                }
                let e = self.parse_expr(true)?;
                let s = kw.span.merge(e.span);
                Ok(JumpStmt::Fail(e, s))
            }
            TokenKind::KwBreak => {
                self.check_loop_jump(kw.span)?;
                Ok(JumpStmt::Break(kw.span))
            }
            TokenKind::KwContinue => {
                self.check_loop_jump(kw.span)?;
                Ok(JumpStmt::Continue(kw.span))
            }
            _ => unreachable!(),
        }
    }

    fn parse_quant(&mut self) -> Result<Expr, Diagnostic> {
        let kw = self.take()?;
        let kind = if kw.kind == TokenKind::KwForall {
            QuantKind::Forall
        } else {
            QuantKind::Exists
        };
        self.expect(TokenKind::LParen)?;
        let var = self.parse_ident()?;
        self.expect(TokenKind::KwIn)?;
        let range = self.parse_range()?;
        self.expect(TokenKind::Colon)?;
        let body = self.parse_expr(true)?;
        let rp = self.expect(TokenKind::RParen)?;
        Ok(Expr {
            kind: ExprKind::Quant {
                kind,
                var,
                range,
                body: Box::new(body),
            },
            span: kw.span.merge(rp.span),
        })
    }

    fn parse_reduce(&mut self) -> Result<Expr, Diagnostic> {
        let kw = self.take()?;
        let kind = if kw.kind == TokenKind::AtSum {
            ReduceKind::Sum
        } else {
            ReduceKind::Count
        };
        self.expect(TokenKind::LParen)?;
        let var = self.parse_ident()?;
        self.expect(TokenKind::KwIn)?;
        let range = self.parse_range()?;
        self.expect(TokenKind::Colon)?;
        let body = self.parse_expr(true)?;
        let rp = self.expect(TokenKind::RParen)?;
        Ok(Expr {
            kind: ExprKind::Reduce {
                kind,
                var,
                range,
                body: Box::new(body),
            },
            span: kw.span.merge(rp.span),
        })
    }

    fn parse_range(&mut self) -> Result<RangeExpr, Diagnostic> {
        let lo = self.parse_expr(true)?;
        let inclusive = if self.accept(TokenKind::DotDot)?.is_some() {
            false
        } else {
            self.expect(TokenKind::DotDotEq)?;
            true
        };
        let hi = self.parse_expr(true)?;
        let span = lo.span.merge(hi.span);
        Ok(RangeExpr {
            lo: Box::new(lo),
            hi: Box::new(hi),
            inclusive,
            span,
        })
    }

    fn parse_pattern(&mut self) -> Result<Pattern, Diagnostic> {
        let first = self.parse_pat_atom()?;
        let start = pat_atom_span(&first);
        let mut end = start;
        let mut atoms = vec![first];
        while self.accept(TokenKind::Pipe)?.is_some() {
            let a = self.parse_pat_atom()?;
            end = pat_atom_span(&a);
            atoms.push(a);
        }
        Ok(Pattern {
            atoms,
            span: start.merge(end),
        })
    }

    fn parse_pat_atom(&mut self) -> Result<PatAtom, Diagnostic> {
        if let Some(u) = self.accept(TokenKind::Underscore)? {
            return Ok(PatAtom::Wildcard(u.span));
        }
        if is_lit_pat_start(self.kind()) {
            let lo = self.parse_lit_pat()?;
            if self.accept(TokenKind::DotDotEq)?.is_some() {
                let hi = self.parse_lit_pat()?;
                let span = lit_pat_span(&lo).merge(lit_pat_span(&hi));
                return Ok(PatAtom::Range { lo, hi, span });
            }
            return Ok(PatAtom::Lit(lo));
        }
        if let Some(dot) = self.accept(TokenKind::Dot)? {
            let name = self.parse_ident()?;
            let mut end = name.span;
            let payload = if self.accept(TokenKind::LParen)?.is_some() {
                let p = self.parse_pattern()?;
                end = self.expect(TokenKind::RParen)?.span;
                Some(Box::new(p))
            } else {
                None
            };
            return Ok(PatAtom::DotVariant {
                name,
                payload,
                span: dot.span.merge(end),
            });
        }
        let path = self.parse_path()?;
        if self.accept(TokenKind::LParen)?.is_some() {
            let p = self.parse_pattern()?;
            let rp = self.expect(TokenKind::RParen)?;
            let span = path.span.merge(rp.span);
            return Ok(PatAtom::TupleVariant {
                path,
                payload: Box::new(p),
                span,
            });
        }
        if self.accept(TokenKind::LBrace)?.is_some() {
            let fields = self.parse_list(
                |k| k == TokenKind::Ident,
                |p| p.parse_field_pat(),
                true,
            )?;
            let rb = self.expect(TokenKind::RBrace)?;
            let span = path.span.merge(rb.span);
            return Ok(PatAtom::Struct { path, fields, span });
        }
        let span = path.span;
        Ok(PatAtom::Path { path, span })
    }

    fn parse_lit_pat(&mut self) -> Result<LitPat, Diagnostic> {
        let tok = self.tok();
        match tok.kind {
            TokenKind::Minus => {
                self.take()?;
                let n = self.expect(TokenKind::IntLit)?;
                let raw = format!("-{}", self.text(n));
                let v = parse_int_literal(self.text(n))
                    .map_err(|e| self.err("L003", e, n.span))?;
                Ok(LitPat::Int(-(v as i128), raw, tok.span.merge(n.span)))
            }
            TokenKind::IntLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let v = parse_int_literal(&raw).map_err(|e| self.err("L003", e, tok.span))?;
                Ok(LitPat::Int(v as i128, raw, tok.span))
            }
            TokenKind::CharLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let s = unescape_str(&raw).map_err(|e| self.err("L001", e, tok.span))?;
                let cp = s.chars().next().unwrap_or('\0') as u32;
                Ok(LitPat::Char(cp, raw, tok.span))
            }
            TokenKind::StrLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let s = unescape_str(&raw).map_err(|e| self.err("L001", e, tok.span))?;
                Ok(LitPat::Str(s, raw, tok.span))
            }
            TokenKind::ByteStrLit => {
                self.take()?;
                let raw = self.text(tok).to_string();
                let b = unescape_bytes(&raw).map_err(|e| self.err("L001", e, tok.span))?;
                Ok(LitPat::ByteStr(b, raw, tok.span))
            }
            TokenKind::KwTrue => {
                self.take()?;
                Ok(LitPat::Bool(true, tok.span))
            }
            TokenKind::KwFalse => {
                self.take()?;
                Ok(LitPat::Bool(false, tok.span))
            }
            _ => Err(self.err("P001", "expected literal pattern", tok.span)),
        }
    }

    fn parse_field_pat(&mut self) -> Result<FieldPat, Diagnostic> {
        let name = self.parse_ident()?;
        let mut end = name.span;
        let pat = if self.accept(TokenKind::Colon)?.is_some() {
            let p = self.parse_pattern()?;
            end = p.span;
            Some(p)
        } else {
            None
        };
        let span = name.span.merge(end);
        Ok(FieldPat { name, pat, span })
    }

    fn parse_block(&mut self) -> Result<Block, Diagnostic> {
        let lb = self.expect(TokenKind::LBrace)?;
        let (stmts, tail) = self.parse_stmts_until(TokenKind::RBrace)?;
        let rb = self.expect(TokenKind::RBrace)?;
        Ok(Block {
            stmts,
            tail,
            span: lb.span.merge(rb.span),
        })
    }

    fn parse_stmts_until(
        &mut self,
        stop: TokenKind,
    ) -> Result<(Vec<Stmt>, Option<Box<Expr>>), Diagnostic> {
        let mut stmts = Vec::new();
        while self.kind() != stop {
            if is_non_expr_stmt_start(self.kind()) {
                stmts.push(self.parse_non_expr_stmt()?);
            } else {
                let expr = self.parse_expr(true)?;
                match self.finish_expr_stmt(expr, stop)? {
                    ExprStmtFinish::Stmt(s) => stmts.push(s),
                    ExprStmtFinish::Tail(e) => return Ok((stmts, Some(Box::new(e)))),
                }
            }
        }
        Ok((stmts, None))
    }

    fn finish_expr_stmt(
        &mut self,
        expr: Expr,
        stop: TokenKind,
    ) -> Result<ExprStmtFinish, Diagnostic> {
        if let Some(semi) = self.accept(TokenKind::Semi)? {
            let span = expr.span.merge(semi.span);
            return Ok(ExprStmtFinish::Stmt(Stmt::Expr {
                expr,
                has_semi: true,
                span,
            }));
        }
        if self.kind().is_assign_op() {
            if !is_place_expr(&expr) {
                return Err(self.err(
                    "P001",
                    "W1: assignment target must be a place",
                    expr.span,
                ));
            }
            let op_tok = self.take()?;
            let op = token_to_assign_op(op_tok.kind);
            let value = self.parse_expr(true)?;
            let semi = self.expect(TokenKind::Semi)?;
            let span = expr.span.merge(semi.span);
            return Ok(ExprStmtFinish::Stmt(Stmt::Assign {
                target: expr,
                op,
                value,
                span,
            }));
        }
        if self.kind() == stop {
            return Ok(ExprStmtFinish::Tail(expr));
        }
        Err(self.err(
            "P001",
            format!("expected ';', found '{}'", self.text(self.tok())),
            self.tok().span,
        ))
    }

    fn parse_non_expr_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        match self.kind() {
            TokenKind::KwLet | TokenKind::KwVar => self.parse_binding(false),
            TokenKind::KwGhost => {
                self.take()?;
                self.parse_binding(true)
            }
            TokenKind::KwIf => self.parse_if_stmt(),
            TokenKind::KwMatch => {
                let m = self.parse_match_expr()?;
                match m.kind {
                    ExprKind::Match { scrutinee, arms } => Ok(Stmt::Match {
                        scrutinee: *scrutinee,
                        arms,
                        span: m.span,
                    }),
                    _ => unreachable!(),
                }
            }
            TokenKind::LBrace => Ok(Stmt::Block(self.parse_block()?)),
            TokenKind::KwWhile => self.parse_while_stmt(),
            TokenKind::KwFor => self.parse_for_stmt(),
            TokenKind::KwWith => self.parse_with_stmt(),
            TokenKind::KwScope => self.parse_scope_stmt(),
            TokenKind::KwReturn => {
                let kw = self.take()?;
                self.check_defer_jump(kw.span)?;
                let val = if self.kind() != TokenKind::Semi {
                    Some(self.parse_expr(true)?)
                } else {
                    None
                };
                let semi = self.expect(TokenKind::Semi)?;
                Ok(Stmt::Return(val, kw.span.merge(semi.span)))
            }
            TokenKind::KwFail => {
                let kw = self.take()?;
                self.check_defer_jump(kw.span)?;
                if !self.fallible {
                    return Err(self.err(
                        "P001",
                        "W4: fail requires a T ! E return type",
                        kw.span,
                    ));
                }
                let val = self.parse_expr(true)?;
                let semi = self.expect(TokenKind::Semi)?;
                Ok(Stmt::Fail(val, kw.span.merge(semi.span)))
            }
            TokenKind::KwBreak => {
                let kw = self.take()?;
                self.check_loop_jump(kw.span)?;
                let semi = self.expect(TokenKind::Semi)?;
                Ok(Stmt::Break(kw.span.merge(semi.span)))
            }
            TokenKind::KwContinue => {
                let kw = self.take()?;
                self.check_loop_jump(kw.span)?;
                let semi = self.expect(TokenKind::Semi)?;
                Ok(Stmt::Continue(kw.span.merge(semi.span)))
            }
            TokenKind::KwAssert => {
                let kw = self.take()?;
                self.assert_depth += 1;
                let expr = self.parse_expr(true);
                self.assert_depth -= 1;
                let expr = expr?;
                let semi = self.expect(TokenKind::Semi)?;
                Ok(Stmt::Assert(expr, kw.span.merge(semi.span)))
            }
            TokenKind::KwDefer | TokenKind::KwErrdefer => {
                let kw = self.take()?;
                let is_err = kw.kind == TokenKind::KwErrdefer;
                if is_err && !self.fallible {
                    return Err(self.err(
                        "P001",
                        "W4: errdefer requires a T ! E return type",
                        kw.span,
                    ));
                }
                self.defer_depth += 1;
                let res = if self.kind() == TokenKind::LBrace {
                    self.parse_block().map(|b| {
                        let s = b.span;
                        (DeferBody::Block(b), s)
                    })
                } else {
                    self.parse_expr(true).and_then(|e| {
                        let semi = self.expect(TokenKind::Semi)?;
                        Ok((DeferBody::Expr(e), semi.span))
                    })
                };
                self.defer_depth -= 1;
                let (body, end) = res?;
                Ok(Stmt::Defer {
                    is_err,
                    body,
                    span: kw.span.merge(end),
                })
            }
            _ => Err(self.err("P001", "expected statement", self.tok().span)),
        }
    }

    fn parse_binding(&mut self, is_ghost: bool) -> Result<Stmt, Diagnostic> {
        let kw = self.take()?;
        if kw.kind == TokenKind::KwVar {
            let name = self.parse_ident()?;
            let ty = if self.accept(TokenKind::Colon)?.is_some() {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(TokenKind::Eq)?;
            let init = self.parse_expr(true)?;
            let semi = self.expect(TokenKind::Semi)?;
            return Ok(Stmt::Var {
                is_ghost,
                name,
                ty,
                init,
                span: kw.span.merge(semi.span),
            });
        }
        if kw.kind != TokenKind::KwLet {
            return Err(self.err(
                "P001",
                "expected 'let' or 'var' after 'ghost'",
                kw.span,
            ));
        }
        let pattern = self.parse_pattern()?;
        let ty = if self.accept(TokenKind::Colon)?.is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.expect(TokenKind::Eq)?;
        let init = self.parse_expr(true)?;
        let else_block = if self.accept(TokenKind::KwElse)?.is_some() {
            Some(self.parse_block()?)
        } else {
            None
        };
        let semi = self.expect(TokenKind::Semi)?;
        Ok(Stmt::Let {
            is_ghost,
            pattern,
            ty,
            init,
            else_block,
            span: kw.span.merge(semi.span),
        })
    }

    fn parse_if_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(TokenKind::KwIf)?;
        let cond = self.parse_expr(false)?;
        let then_block = self.parse_block()?;
        let mut end = then_block.span;
        let else_branch = if self.accept(TokenKind::KwElse)?.is_some() {
            if self.kind() == TokenKind::KwIf {
                let s = self.parse_if_stmt()?;
                end = stmt_span(&s);
                Some(StmtElse::If(Box::new(s)))
            } else {
                let b = self.parse_block()?;
                end = b.span;
                Some(StmtElse::Block(b))
            }
        } else {
            None
        };
        Ok(Stmt::If {
            cond,
            then_block,
            else_branch,
            span: kw.span.merge(end),
        })
    }

    fn parse_while_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(TokenKind::KwWhile)?;
        let cond = self.parse_expr(false)?;
        let (invariants, decreases, bound) = self.parse_loop_clauses(true)?;
        self.loop_depth += 1;
        let body = self.parse_block();
        self.loop_depth -= 1;
        let body = body?;
        let span = kw.span.merge(body.span);
        Ok(Stmt::While {
            cond,
            invariants,
            decreases,
            bound,
            body,
            span,
        })
    }

    fn parse_for_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(TokenKind::KwFor)?;
        let pat = self.parse_pattern()?;
        let var = match pat.atoms.as_slice() {
            [PatAtom::Path { path, .. }] if path.segments.len() == 1 => path.segments[0].clone(),
            _ => {
                return Err(self.err(
                    "P001",
                    "W1: a for pattern must be a single identifier",
                    pat.span,
                ));
            }
        };
        self.expect(TokenKind::KwIn)?;
        let iter_lo = self.parse_expr(false)?;
        let iter_hi = if self.accept(TokenKind::DotDot)?.is_some() {
            Some((self.parse_expr(false)?, false))
        } else if self.accept(TokenKind::DotDotEq)?.is_some() {
            Some((self.parse_expr(false)?, true))
        } else {
            None
        };
        let (invariants, _, _) = self.parse_loop_clauses(false)?;
        self.loop_depth += 1;
        let body = self.parse_block();
        self.loop_depth -= 1;
        let body = body?;
        let span = kw.span.merge(body.span);
        Ok(Stmt::For {
            var,
            iter_lo,
            iter_hi,
            invariants,
            body,
            span,
        })
    }

    fn parse_loop_clauses(
        &mut self,
        allow_termination: bool,
    ) -> Result<(Vec<Expr>, Option<Expr>, Option<Expr>), Diagnostic> {
        let mut invariants = Vec::new();
        let mut decreases = None;
        let mut bound = None;
        let mut last_rank: i8 = -1;

        while matches!(
            self.kind(),
            TokenKind::KwInvariant | TokenKind::KwDecreases | TokenKind::KwBound
        ) {
            let kw = self.take()?;
            let rank: i8 = match kw.kind {
                TokenKind::KwInvariant => 0,
                TokenKind::KwDecreases => 1,
                TokenKind::KwBound => 2,
                _ => unreachable!(),
            };
            if !allow_termination && rank > 0 {
                return Err(self.err(
                    "P001",
                    "W2: a for loop takes only invariant clauses",
                    kw.span,
                ));
            }
            if rank < last_rank || (rank > 0 && rank == last_rank) {
                return Err(self.err(
                    "P001",
                    "W2: loop clauses are out of order or repeated",
                    kw.span,
                ));
            }
            last_rank = rank;
            let saved = self.clause;
            self.clause = if rank == 0 {
                ClauseCtx::LoopInvariant
            } else {
                ClauseCtx::None
            };
            let expr = self.parse_expr(false);
            self.clause = saved;
            let expr = expr?;
            match rank {
                0 => invariants.push(expr),
                1 => decreases = Some(expr),
                2 => bound = Some(expr),
                _ => unreachable!(),
            }
        }
        Ok((invariants, decreases, bound))
    }

    fn parse_with_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(TokenKind::KwWith)?;
        let bindings = self.parse_list(
            |k| matches!(k, TokenKind::KwInout | TokenKind::KwCap | TokenKind::Ident),
            |p| {
                let start = p.tok().span;
                let mode = match p.kind() {
                    TokenKind::KwInout => {
                        p.take()?;
                        RetMode::Inout
                    }
                    TokenKind::KwCap => {
                        p.take()?;
                        RetMode::Cap
                    }
                    _ => RetMode::Value,
                };
                let name = p.parse_ident()?;
                p.expect(TokenKind::Eq)?;
                let expr = p.parse_expr(false)?;
                let span = start.merge(expr.span);
                Ok(WithBind {
                    mode,
                    name,
                    expr,
                    span,
                })
            },
            false,
        )?;
        let body = self.parse_block()?;
        let span = kw.span.merge(body.span);
        Ok(Stmt::With {
            bindings,
            body,
            span,
        })
    }

    fn parse_scope_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(TokenKind::KwScope)?;
        self.expect(TokenKind::KwCap)?;
        let cap_name = self.parse_ident()?;
        self.expect(TokenKind::LBrace)?;
        let mut spawns = vec![self.parse_spawn()?];
        while self.kind() == TokenKind::KwSpawn {
            spawns.push(self.parse_spawn()?);
        }
        self.expect(TokenKind::RBrace)?;
        self.expect(TokenKind::KwJoin)?;
        let join_block = self.parse_block()?;
        let span = kw.span.merge(join_block.span);
        Ok(Stmt::Scope {
            cap_name,
            spawns,
            join_block,
            span,
        })
    }

    fn parse_spawn(&mut self) -> Result<SpawnStmt, Diagnostic> {
        let kw = self.expect(TokenKind::KwSpawn)?;
        let name = self.parse_ident()?;
        self.expect(TokenKind::Eq)?;
        let callee = self.parse_path()?;
        let (args, _) = self.parse_args()?;
        let semi = self.expect(TokenKind::Semi)?;
        Ok(SpawnStmt {
            name,
            callee,
            args,
            span: kw.span.merge(semi.span),
        })
    }

    fn check_loop_jump(&self, span: Span) -> Result<(), Diagnostic> {
        if self.loop_depth == 0 || self.defer_depth > 0 {
            return Err(self.err(
                "P001",
                "W4: break and continue must be inside a loop and outside any defer",
                span,
            ));
        }
        Ok(())
    }

    fn check_defer_jump(&self, span: Span) -> Result<(), Diagnostic> {
        if self.defer_depth > 0 {
            return Err(self.err(
                "T043",
                "defer/errdefer may not jump out of its body",
                span,
            ));
        }
        Ok(())
    }
}

enum ExprStmtFinish {
    Stmt(Stmt),
    Tail(Expr),
}

fn stmt_if_to_expr(
    cond: &Expr,
    then_block: &Block,
    eb: &StmtElse,
    span: Span,
) -> Option<Expr> {
    let else_branch = match eb {
        StmtElse::Block(b) => ElseBranch::Block(b.clone()),
        StmtElse::If(inner) => match inner.as_ref() {
            Stmt::If {
                cond: c2,
                then_block: t2,
                else_branch: Some(e2),
                span: s2,
            } => ElseBranch::If(stmt_if_to_expr(c2, t2, e2, *s2)?),
            _ => return None,
        },
    };
    Some(Expr {
        kind: ExprKind::If {
            cond: Box::new(cond.clone()),
            then_block: then_block.clone(),
            else_branch: Box::new(else_branch),
        },
        span,
    })
}

fn is_item_start(k: TokenKind) -> bool {
    k.is_attr()
        || matches!(
            k,
            TokenKind::KwPub
                | TokenKind::KwUse
                | TokenKind::KwConst
                | TokenKind::KwType
                | TokenKind::KwStruct
                | TokenKind::KwLinear
                | TokenKind::KwView
                | TokenKind::KwEnum
                | TokenKind::KwTrait
                | TokenKind::KwImpl
                | TokenKind::KwCap
                | TokenKind::KwFn
                | TokenKind::KwLemma
                | TokenKind::KwComptime
                | TokenKind::KwGhost
        )
}

fn is_mode(k: TokenKind) -> bool {
    matches!(k, TokenKind::KwInout | TokenKind::KwTake | TokenKind::KwCap)
}

fn is_type_start(k: TokenKind) -> bool {
    matches!(k, TokenKind::Question | TokenKind::LBracket | TokenKind::Ident)
}

fn is_type_arg_start(k: TokenKind) -> bool {
    is_type_start(k)
        || matches!(
            k,
            TokenKind::IntLit
                | TokenKind::CharLit
                | TokenKind::KwTrue
                | TokenKind::KwFalse
                | TokenKind::Minus
                | TokenKind::LParen
        )
}

fn is_type_arg_binop(k: TokenKind) -> bool {
    matches!(
        k,
        TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::Percent
    )
}

fn path_to_expr(path: &Path) -> Expr {
    let mut iter = path.segments.iter();
    let first = iter.next().expect("non-empty path");
    let mut e = Expr {
        kind: ExprKind::Ident(first.clone()),
        span: first.span,
    };
    for seg in iter {
        let span = e.span.merge(seg.span);
        e = Expr {
            kind: ExprKind::Field {
                base: Box::new(e),
                field: seg.clone(),
            },
            span,
        };
    }
    e
}

fn is_lit_pat_start(k: TokenKind) -> bool {
    matches!(
        k,
        TokenKind::IntLit
            | TokenKind::CharLit
            | TokenKind::StrLit
            | TokenKind::ByteStrLit
            | TokenKind::KwTrue
            | TokenKind::KwFalse
            | TokenKind::Minus
    )
}

fn is_expr_start(k: TokenKind) -> bool {
    k.is_at_fn()
        || k.is_reducer()
        || matches!(
            k,
            TokenKind::IntLit
                | TokenKind::FloatLit
                | TokenKind::CharLit
                | TokenKind::StrLit
                | TokenKind::ByteStrLit
                | TokenKind::KwTrue
                | TokenKind::KwFalse
                | TokenKind::Minus
                | TokenKind::Bang
                | TokenKind::Tilde
                | TokenKind::KwTry
                | TokenKind::KwCopy
                | TokenKind::Ident
                | TokenKind::Dot
                | TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::KwIf
                | TokenKind::KwMatch
                | TokenKind::KwForall
                | TokenKind::KwExists
        )
}

fn is_expr_continuation(k: TokenKind) -> bool {
    matches!(
        k,
        TokenKind::EqEq
            | TokenKind::Ne
            | TokenKind::Lt
            | TokenKind::Le
            | TokenKind::Gt
            | TokenKind::Ge
            | TokenKind::Shl
            | TokenKind::Shr
            | TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::Percent
            | TokenKind::Amp
            | TokenKind::Pipe
            | TokenKind::Caret
            | TokenKind::AndAnd
            | TokenKind::OrOr
            | TokenKind::Imply
            | TokenKind::Dot
            | TokenKind::LParen
            | TokenKind::LBracket
    )
}

fn is_jump(k: TokenKind) -> bool {
    matches!(
        k,
        TokenKind::KwReturn | TokenKind::KwFail | TokenKind::KwBreak | TokenKind::KwContinue
    )
}

fn is_non_expr_stmt_start(k: TokenKind) -> bool {
    is_jump(k)
        || matches!(
            k,
            TokenKind::KwLet
                | TokenKind::KwVar
                | TokenKind::KwGhost
                | TokenKind::KwIf
                | TokenKind::KwMatch
                | TokenKind::LBrace
                | TokenKind::KwWhile
                | TokenKind::KwFor
                | TokenKind::KwWith
                | TokenKind::KwScope
                | TokenKind::KwAssert
                | TokenKind::KwDefer
                | TokenKind::KwErrdefer
        )
}

fn token_to_attr_kind(k: TokenKind) -> AttrKind {
    match k {
        TokenKind::AtDerive => AttrKind::Derive,
        TokenKind::AtBits => AttrKind::Bits,
        TokenKind::AtTest => AttrKind::Test,
        TokenKind::AtFuel => AttrKind::Fuel,
        TokenKind::AtTrusted => AttrKind::Trusted,
        TokenKind::AtAffine => AttrKind::Affine,
        _ => unreachable!(),
    }
}

fn token_to_mode(k: TokenKind) -> Mode {
    match k {
        TokenKind::KwInout => Mode::Inout,
        TokenKind::KwTake => Mode::Take,
        TokenKind::KwCap => Mode::Cap,
        _ => unreachable!(),
    }
}

fn token_to_at_fn(k: TokenKind) -> AtFn {
    match k {
        TokenKind::AtWrapAdd => AtFn::WrapAdd,
        TokenKind::AtWrapSub => AtFn::WrapSub,
        TokenKind::AtWrapMul => AtFn::WrapMul,
        TokenKind::AtWrapShl => AtFn::WrapShl,
        TokenKind::AtSatAdd => AtFn::SatAdd,
        TokenKind::AtSatSub => AtFn::SatSub,
        TokenKind::AtSatMul => AtFn::SatMul,
        TokenKind::AtBitcast => AtFn::Bitcast,
        TokenKind::AtSizeOf => AtFn::SizeOf,
        TokenKind::AtAlignOf => AtFn::AlignOf,
        _ => unreachable!(),
    }
}

fn token_to_cmp_op(k: TokenKind) -> Option<BinOp> {
    Some(match k {
        TokenKind::EqEq => BinOp::Eq,
        TokenKind::Ne => BinOp::Ne,
        TokenKind::Lt => BinOp::Lt,
        TokenKind::Le => BinOp::Le,
        TokenKind::Gt => BinOp::Gt,
        TokenKind::Ge => BinOp::Ge,
        _ => return None,
    })
}

fn token_to_bit_op(k: TokenKind) -> Option<BinOp> {
    Some(match k {
        TokenKind::Amp => BinOp::BitAnd,
        TokenKind::Pipe => BinOp::BitOr,
        TokenKind::Caret => BinOp::BitXor,
        _ => return None,
    })
}

fn token_to_shift_op(k: TokenKind) -> Option<BinOp> {
    Some(match k {
        TokenKind::Shl => BinOp::Shl,
        TokenKind::Shr => BinOp::Shr,
        _ => return None,
    })
}

fn token_to_mul_op(k: TokenKind) -> Option<BinOp> {
    Some(match k {
        TokenKind::Star => BinOp::Mul,
        TokenKind::Slash => BinOp::Div,
        TokenKind::Percent => BinOp::Rem,
        _ => return None,
    })
}

fn token_to_add_op(k: TokenKind) -> Option<BinOp> {
    Some(match k {
        TokenKind::Plus => BinOp::Add,
        TokenKind::Minus => BinOp::Sub,
        _ => return None,
    })
}

fn token_to_assign_op(k: TokenKind) -> AssignOp {
    match k {
        TokenKind::Eq => AssignOp::Assign,
        TokenKind::PlusEq => AssignOp::AddAssign,
        TokenKind::MinusEq => AssignOp::SubAssign,
        TokenKind::StarEq => AssignOp::MulAssign,
        TokenKind::SlashEq => AssignOp::DivAssign,
        TokenKind::PercentEq => AssignOp::RemAssign,
        TokenKind::AmpEq => AssignOp::BitAndAssign,
        TokenKind::PipeEq => AssignOp::BitOrAssign,
        TokenKind::CaretEq => AssignOp::BitXorAssign,
        TokenKind::ShlEq => AssignOp::ShlAssign,
        TokenKind::ShrEq => AssignOp::ShrAssign,
        _ => unreachable!(),
    }
}

fn decl_span(d: &Decl) -> Span {
    match d {
        Decl::Use(x) => x.span,
        Decl::Const(x) => x.span,
        Decl::Type(x) => x.span,
        Decl::Struct(x) => x.span,
        Decl::Enum(x) => x.span,
        Decl::Trait(x) => x.span,
        Decl::Impl(x) => x.span,
        Decl::Cap(x) => x.span,
        Decl::Fn(x) => x.span,
        Decl::Lemma(x) => x.span,
        Decl::ComptimeAssert(x) => x.span,
    }
}

fn jump_span(j: &JumpStmt) -> Span {
    match j {
        JumpStmt::Return(_, s)
        | JumpStmt::Fail(_, s)
        | JumpStmt::Break(s)
        | JumpStmt::Continue(s) => *s,
    }
}

fn pat_atom_span(a: &PatAtom) -> Span {
    match a {
        PatAtom::Wildcard(s)
        | PatAtom::Range { span: s, .. }
        | PatAtom::DotVariant { span: s, .. }
        | PatAtom::Path { span: s, .. }
        | PatAtom::TupleVariant { span: s, .. }
        | PatAtom::Struct { span: s, .. } => *s,
        PatAtom::Lit(l) => lit_pat_span(l),
    }
}

fn lit_pat_span(l: &LitPat) -> Span {
    match l {
        LitPat::Int(_, _, s)
        | LitPat::Char(_, _, s)
        | LitPat::Str(_, _, s)
        | LitPat::ByteStr(_, _, s)
        | LitPat::Bool(_, s) => *s,
    }
}

fn stmt_span(s: &Stmt) -> Span {
    match s {
        Stmt::Let { span, .. }
        | Stmt::Var { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::Expr { span, .. }
        | Stmt::If { span, .. }
        | Stmt::Match { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::With { span, .. }
        | Stmt::Scope { span, .. }
        | Stmt::Return(_, span)
        | Stmt::Fail(_, span)
        | Stmt::Break(span)
        | Stmt::Continue(span)
        | Stmt::Assert(_, span)
        | Stmt::Defer { span, .. } => *span,
        Stmt::Block(b) => b.span,
    }
}
