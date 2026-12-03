use bl_diag::Span;

/// An identifier with its source span.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

impl Ident {
    pub fn new(name: impl Into<String>, span: Span) -> Self {
        Self {
            name: name.into(),
            span,
        }
    }
}

/// Dotted path: `a.b.c`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Path {
    pub segments: Vec<Ident>,
    pub span: Span,
}

impl Path {
    pub fn as_single(&self) -> Option<&Ident> {
        if self.segments.len() == 1 {
            Some(&self.segments[0])
        } else {
            None
        }
    }

    pub fn dotted(&self) -> String {
        self.segments
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(".")
    }
}

/// Complete BiggerLang source file.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub items: Vec<Item>,
    pub span: Span,
}

/// Closed attribute kinds (§2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AttrKind {
    Derive,
    Bits,
    Test,
    Fuel,
    Trusted,
    Affine,
}

impl AttrKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AttrKind::Derive => "@derive",
            AttrKind::Bits => "@bits",
            AttrKind::Test => "@test",
            AttrKind::Fuel => "@fuel",
            AttrKind::Trusted => "@trusted",
            AttrKind::Affine => "@affine",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttrArg {
    Ident(Ident),
    Int(u128, String, Span),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub kind: AttrKind,
    pub args: Option<Vec<AttrArg>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub attrs: Vec<Attr>,
    pub is_pub: bool,
    pub decl: Decl,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decl {
    Use(UseDecl),
    Const(ConstDecl),
    Type(TypeDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Trait(TraitDecl),
    Impl(ImplDecl),
    Cap(CapDecl),
    Fn(FnDecl),
    Lemma(LemmaDecl),
    ComptimeAssert(ComptimeAssertDecl),
}

#[derive(Debug, Clone, PartialEq)]
pub struct UseDecl {
    pub path: Path,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstDecl {
    pub name: Ident,
    pub ty: TypeExpr,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDecl {
    pub name: Ident,
    pub tparams: Vec<TParam>,
    pub ty: TypeExpr,
    pub refinement: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StructKind {
    Plain,
    Linear,
    View,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    pub kind: StructKind,
    pub name: Ident,
    pub tparams: Vec<TParam>,
    pub fields: Vec<FieldDecl>,
    pub invariants: Vec<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDecl {
    pub is_pub: bool,
    pub is_ghost: bool,
    pub name: Ident,
    pub ty: TypeExpr,
    pub where_clause: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    pub name: Ident,
    pub tparams: Vec<TParam>,
    pub variants: Vec<VariantDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VariantDecl {
    Spread { path: Path, span: Span },
    Variant {
        name: Ident,
        payload: Option<TypeExpr>,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraitDecl {
    pub name: Ident,
    pub items: Vec<TraitItem>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TraitItem {
    Fn(FnDecl),
    Lemma(LemmaDecl),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImplDecl {
    pub tparams: Vec<TParam>,
    pub head: NomType,
    pub target: Option<NomType>,
    pub items: Vec<ImplItem>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImplItem {
    pub is_pub: bool,
    pub kind: ImplItemKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ImplItemKind {
    Fn(FnDecl),
    Lemma(LemmaDecl),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapDecl {
    pub name: Ident,
    pub fields: Vec<CapField>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapField {
    pub name: Ident,
    pub path: Path,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FnKind {
    Normal,
    Ghost,
    Comptime,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub kind: FnKind,
    pub name: Ident,
    pub tparams: Vec<TParam>,
    pub params: Vec<Param>,
    pub ret: Option<RetType>,
    pub clauses: Vec<Clause>,
    /// `inout` parameters receiving implicit `ensures err p == old(p)` (§6.1).
    pub default_failure_frames: Vec<Ident>,
    pub body: Option<Block>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LemmaDecl {
    pub name: Ident,
    pub tparams: Vec<TParam>,
    pub params: Vec<Param>,
    pub clauses: Vec<Clause>,
    pub body: Option<Block>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComptimeAssertDecl {
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TParam {
    Type {
        name: Ident,
        bounds: Vec<Path>,
        span: Span,
    },
    Const {
        name: Ident,
        ty: TypeExpr,
        span: Span,
    },
    /// QTT-0 erased dependent value-index parameter (`ghost n: usize`, R83).
    Ghost {
        name: Ident,
        ty: TypeExpr,
        span: Span,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    In,
    Inout,
    Take,
    Cap,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::In => "in",
            Mode::Inout => "inout",
            Mode::Take => "take",
            Mode::Cap => "cap",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub mode: Mode,
    pub explicit_mode: bool,
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub where_clause: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RetMode {
    Value,
    Inout,
    Cap,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetType {
    pub mode: RetMode,
    pub binder: Option<Ident>,
    pub ty: TypeExpr,
    pub origin: Option<Ident>,
    pub where_clause: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClauseKind {
    Requires,
    Ensures,
    EnsuresErr,
    Decreases,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clause {
    pub kind: ClauseKind,
    pub expr: Expr,
    pub span: Span,
}

/// Surface type expressions (§3.3).
#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    ErrorUnion {
        ok: Box<TypeExpr>,
        err: Box<TypeExpr>,
        span: Span,
    },
    Option {
        inner: Box<TypeExpr>,
        span: Span,
    },
    Array {
        elem: Box<TypeExpr>,
        len: Box<Expr>,
        span: Span,
    },
    Slice {
        elem: Box<TypeExpr>,
        span: Span,
    },
    Nom(NomType),
}

impl TypeExpr {
    pub fn span(&self) -> Span {
        match self {
            TypeExpr::ErrorUnion { span, .. }
            | TypeExpr::Option { span, .. }
            | TypeExpr::Array { span, .. }
            | TypeExpr::Slice { span, .. } => *span,
            TypeExpr::Nom(n) => n.span,
        }
    }

    pub fn is_error_union(&self) -> bool {
        matches!(self, TypeExpr::ErrorUnion { .. })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NomType {
    pub path: Path,
    pub args: Vec<TypeArg>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeArg {
    Type(TypeExpr),
    ConstExpr(Expr),
    IntLit(i128, String, Span),
    CharLit(u32, String, Span),
    BoolLit(bool, Span),
}

/// Expressions (§3.4).
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinOp {
    Imply,
    And,
    Or,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl BinOp {
    pub fn as_str(self) -> &'static str {
        match self {
            BinOp::Imply => "==>",
            BinOp::And => "&&",
            BinOp::Or => "||",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Neg,
    Not,
    BitNot,
    Try,
    Copy,
}

impl UnaryOp {
    pub fn as_str(self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
            UnaryOp::BitNot => "~",
            UnaryOp::Try => "try",
            UnaryOp::Copy => "copy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
    BitAndAssign,
    BitOrAssign,
    BitXorAssign,
    ShlAssign,
    ShrAssign,
}

impl AssignOp {
    pub fn as_str(self) -> &'static str {
        match self {
            AssignOp::Assign => "=",
            AssignOp::AddAssign => "+=",
            AssignOp::SubAssign => "-=",
            AssignOp::MulAssign => "*=",
            AssignOp::DivAssign => "/=",
            AssignOp::RemAssign => "%=",
            AssignOp::BitAndAssign => "&=",
            AssignOp::BitOrAssign => "|=",
            AssignOp::BitXorAssign => "^=",
            AssignOp::ShlAssign => "<<=",
            AssignOp::ShrAssign => ">>=",
        }
    }

    pub fn to_binop(self) -> Option<BinOp> {
        match self {
            AssignOp::Assign => None,
            AssignOp::AddAssign => Some(BinOp::Add),
            AssignOp::SubAssign => Some(BinOp::Sub),
            AssignOp::MulAssign => Some(BinOp::Mul),
            AssignOp::DivAssign => Some(BinOp::Div),
            AssignOp::RemAssign => Some(BinOp::Rem),
            AssignOp::BitAndAssign => Some(BinOp::BitAnd),
            AssignOp::BitOrAssign => Some(BinOp::BitOr),
            AssignOp::BitXorAssign => Some(BinOp::BitXor),
            AssignOp::ShlAssign => Some(BinOp::Shl),
            AssignOp::ShrAssign => Some(BinOp::Shr),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AtFn {
    WrapAdd,
    WrapSub,
    WrapMul,
    WrapShl,
    SatAdd,
    SatSub,
    SatMul,
    Bitcast,
    SizeOf,
    AlignOf,
}

impl AtFn {
    pub fn as_str(self) -> &'static str {
        match self {
            AtFn::WrapAdd => "@wrap_add",
            AtFn::WrapSub => "@wrap_sub",
            AtFn::WrapMul => "@wrap_mul",
            AtFn::WrapShl => "@wrap_shl",
            AtFn::SatAdd => "@sat_add",
            AtFn::SatSub => "@sat_sub",
            AtFn::SatMul => "@sat_mul",
            AtFn::Bitcast => "@bitcast",
            AtFn::SizeOf => "@size_of",
            AtFn::AlignOf => "@align_of",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuantKind {
    Forall,
    Exists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReduceKind {
    Sum,
    Count,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Int(u128, String),
    Float(f64, String),
    Char(u32, String),
    Str(String, String),
    ByteStr(Vec<u8>, String),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    pub mode: Mode,
    pub explicit_mode: bool,
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum IndexArg {
    Expr(Expr),
    Range {
        lo: Option<Box<Expr>>,
        hi: Option<Box<Expr>>,
        inclusive: bool,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldInit {
    pub name: Ident,
    pub value: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: ArmBody,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArmBody {
    Block(Block),
    Expr(Expr),
    Jump(JumpStmt),
}

#[derive(Debug, Clone, PartialEq)]
pub enum JumpStmt {
    Return(Option<Expr>, Span),
    Fail(Expr, Span),
    Break(Span),
    Continue(Span),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RangeExpr {
    pub lo: Box<Expr>,
    pub hi: Box<Expr>,
    pub inclusive: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Lit(Literal),
    Ident(Ident),
    DotIdent(Ident),
    Paren(Box<Expr>),
    ArrayList(Vec<Expr>),
    ArrayRepeat {
        elem: Box<Expr>,
        len: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Field {
        base: Box<Expr>,
        field: Ident,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    /// Unified R-INST node: either generic instantiation or indexing/slicing.
    Bracket {
        base: Box<Expr>,
        args: Vec<IndexArg>,
    },
    StructLit {
        head: Box<Expr>,
        fields: Vec<FieldInit>,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_branch: Box<ElseBranch>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Quant {
        kind: QuantKind,
        var: Ident,
        range: RangeExpr,
        body: Box<Expr>,
    },
    Reduce {
        kind: ReduceKind,
        var: Ident,
        range: RangeExpr,
        body: Box<Expr>,
    },
    AtCall {
        func: AtFn,
        args: Vec<Arg>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ElseBranch {
    Block(Block),
    If(Expr),
}

/// Patterns (§3.4).
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub atoms: Vec<PatAtom>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatAtom {
    Wildcard(Span),
    Lit(LitPat),
    Range {
        lo: LitPat,
        hi: LitPat,
        span: Span,
    },
    DotVariant {
        name: Ident,
        payload: Option<Box<Pattern>>,
        span: Span,
    },
    Path {
        path: Path,
        span: Span,
    },
    TupleVariant {
        path: Path,
        payload: Box<Pattern>,
        span: Span,
    },
    Struct {
        path: Path,
        fields: Vec<FieldPat>,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum LitPat {
    Int(i128, String, Span),
    Char(u32, String, Span),
    Str(String, String, Span),
    ByteStr(Vec<u8>, String, Span),
    Bool(bool, Span),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldPat {
    pub name: Ident,
    pub pat: Option<Pattern>,
    pub span: Span,
}

/// Blocks and statements (§3.5).
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Let {
        is_ghost: bool,
        pattern: Pattern,
        ty: Option<TypeExpr>,
        init: Expr,
        else_block: Option<Block>,
        span: Span,
    },
    Var {
        is_ghost: bool,
        name: Ident,
        ty: Option<TypeExpr>,
        init: Expr,
        span: Span,
    },
    Assign {
        target: Expr,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    Expr {
        expr: Expr,
        has_semi: bool,
        span: Span,
    },
    If {
        cond: Expr,
        then_block: Block,
        else_branch: Option<StmtElse>,
        span: Span,
    },
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
        span: Span,
    },
    Block(Block),
    While {
        cond: Expr,
        invariants: Vec<Expr>,
        decreases: Option<Expr>,
        bound: Option<Expr>,
        body: Block,
        span: Span,
    },
    For {
        var: Ident,
        iter_lo: Expr,
        iter_hi: Option<(Expr, bool)>,
        invariants: Vec<Expr>,
        body: Block,
        span: Span,
    },
    With {
        bindings: Vec<WithBind>,
        body: Block,
        span: Span,
    },
    Scope {
        cap_name: Ident,
        spawns: Vec<SpawnStmt>,
        join_block: Block,
        span: Span,
    },
    Return(Option<Expr>, Span),
    Fail(Expr, Span),
    Break(Span),
    Continue(Span),
    Assert(Expr, Span),
    Defer {
        is_err: bool,
        body: DeferBody,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtElse {
    Block(Block),
    If(Box<Stmt>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WithBind {
    pub mode: RetMode,
    pub name: Ident,
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpawnStmt {
    pub name: Ident,
    pub callee: Path,
    pub args: Vec<Arg>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeferBody {
    Block(Block),
    Expr(Expr),
}

/// Collect root identifiers referenced outside `old(...)` in an expression (for §6.1 default failure frame).
pub fn collect_free_roots_outside_old(expr: &Expr, out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Lit(_) | ExprKind::DotIdent(_) => {}
        ExprKind::Ident(id) => {
            if !out.contains(&id.name) {
                out.push(id.name.clone());
            }
        }
        ExprKind::Paren(e) | ExprKind::Unary { expr: e, .. } => {
            collect_free_roots_outside_old(e, out);
        }
        ExprKind::Binary { left, right, .. } => {
            collect_free_roots_outside_old(left, out);
            collect_free_roots_outside_old(right, out);
        }
        ExprKind::Field { base, .. } => {
            collect_free_roots_outside_old(base, out);
        }
        ExprKind::Call { callee, args } => {
            if let ExprKind::Ident(id) = &callee.kind {
                if id.name == "old" {
                    return;
                }
            }
            collect_free_roots_outside_old(callee, out);
            for a in args {
                collect_free_roots_outside_old(&a.expr, out);
            }
        }
        ExprKind::AtCall { args, .. } => {
            for a in args {
                collect_free_roots_outside_old(&a.expr, out);
            }
        }
        ExprKind::Bracket { base, args } => {
            collect_free_roots_outside_old(base, out);
            for a in args {
                match a {
                    IndexArg::Expr(e) => collect_free_roots_outside_old(e, out),
                    IndexArg::Range { lo, hi, .. } => {
                        if let Some(l) = lo {
                            collect_free_roots_outside_old(l, out);
                        }
                        if let Some(h) = hi {
                            collect_free_roots_outside_old(h, out);
                        }
                    }
                }
            }
        }
        ExprKind::ArrayList(es) => {
            for e in es {
                collect_free_roots_outside_old(e, out);
            }
        }
        ExprKind::ArrayRepeat { elem, len } => {
            collect_free_roots_outside_old(elem, out);
            collect_free_roots_outside_old(len, out);
        }
        ExprKind::StructLit { head, fields } => {
            collect_free_roots_outside_old(head, out);
            for f in fields {
                if let Some(v) = &f.value {
                    collect_free_roots_outside_old(v, out);
                } else if !out.contains(&f.name.name) {
                    out.push(f.name.name.clone());
                }
            }
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_free_roots_outside_old(cond, out);
            collect_block_roots(then_block, out);
            match else_branch.as_ref() {
                ElseBranch::Block(b) => collect_block_roots(b, out),
                ElseBranch::If(e) => collect_free_roots_outside_old(e, out),
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_free_roots_outside_old(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_free_roots_outside_old(g, out);
                }
                match &arm.body {
                    ArmBody::Block(b) => collect_block_roots(b, out),
                    ArmBody::Expr(e) => collect_free_roots_outside_old(e, out),
                    ArmBody::Jump(JumpStmt::Return(Some(e), _))
                    | ArmBody::Jump(JumpStmt::Fail(e, _)) => {
                        collect_free_roots_outside_old(e, out);
                    }
                    ArmBody::Jump(_) => {}
                }
            }
        }
        ExprKind::Quant {
            var, range, body, ..
        }
        | ExprKind::Reduce {
            var, range, body, ..
        } => {
            collect_free_roots_outside_old(&range.lo, out);
            collect_free_roots_outside_old(&range.hi, out);
            let mut inner = Vec::new();
            collect_free_roots_outside_old(body, &mut inner);
            for name in inner {
                if name != var.name && !out.contains(&name) {
                    out.push(name);
                }
            }
        }
    }
}

fn collect_block_roots(b: &Block, out: &mut Vec<String>) {
    for st in &b.stmts {
        match st {
            Stmt::Expr { expr, .. } | Stmt::Assert(expr, _) | Stmt::Fail(expr, _) => {
                collect_free_roots_outside_old(expr, out);
            }
            Stmt::Return(Some(e), _) => collect_free_roots_outside_old(e, out),
            Stmt::Let {
                init, else_block, ..
            } => {
                collect_free_roots_outside_old(init, out);
                if let Some(eb) = else_block {
                    collect_block_roots(eb, out);
                }
            }
            Stmt::Var { init, .. } => collect_free_roots_outside_old(init, out),
            Stmt::Assign { target, value, .. } => {
                collect_free_roots_outside_old(target, out);
                collect_free_roots_outside_old(value, out);
            }
            Stmt::Block(sub) => collect_block_roots(sub, out),
            _ => {}
        }
    }
    if let Some(t) = &b.tail {
        collect_free_roots_outside_old(t, out);
    }
}

/// Check if an expression is a pure dotted path (`a.b.c`).
pub fn is_path_expr(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Ident(_) => true,
        ExprKind::Field { base, .. } => is_path_expr(base),
        _ => false,
    }
}

/// Check if an expression is a valid assignment place (`x`, `p.f`, `p[i]`).
pub fn is_place_expr(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Ident(_) => true,
        ExprKind::Field { base, .. } => is_place_expr(base),
        ExprKind::Bracket { base, args } => {
            args.len() == 1
                && matches!(args[0], IndexArg::Expr(_))
                && is_place_expr(base)
        }
        _ => false,
    }
}
