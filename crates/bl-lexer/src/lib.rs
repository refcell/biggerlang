use bl_diag::{Diagnostic, FileId, FixHint, Span};

/// All token kinds for BiggerLang v0.1 (§2–§3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    // 50 reserved keywords (§2.1)
    KwUse,
    KwPub,
    KwFn,
    KwStruct,
    KwEnum,
    KwTrait,
    KwImpl,
    KwType,
    KwConst,
    KwComptime,
    KwLinear,
    KwView,
    KwLet,
    KwVar,
    KwIf,
    KwElse,
    KwMatch,
    KwFor,
    KwIn,
    KwWhile,
    KwBound,
    KwBreak,
    KwContinue,
    KwReturn,
    KwTry,
    KwFail,
    KwDefer,
    KwErrdefer,
    KwInout,
    KwTake,
    KwCopy,
    KwFrom,
    KwWith,
    KwCap,
    KwScope,
    KwSpawn,
    KwJoin,
    KwRequires,
    KwEnsures,
    KwErr,
    KwInvariant,
    KwDecreases,
    KwAssert,
    KwWhere,
    KwForall,
    KwExists,
    KwGhost,
    KwLemma,
    KwTrue,
    KwFalse,

    // Closed @ token set (§2.2)
    AtDerive,
    AtBits,
    AtTest,
    AtFuel,
    AtTrusted,
    AtAffine,
    AtSum,
    AtCount,
    AtWrapAdd,
    AtWrapSub,
    AtWrapMul,
    AtWrapShl,
    AtSatAdd,
    AtSatSub,
    AtSatMul,
    AtBitcast,
    AtSizeOf,
    AtAlignOf,

    // Identifiers & literals
    Ident,
    Underscore,
    IntLit,
    FloatLit,
    CharLit,
    StrLit,
    ByteStrLit,

    // Punctuation & operators (maximal munch §3.1)
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Imply,
    Eq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Dot,
    DotDot,
    DotDotEq,
    Comma,
    Colon,
    Semi,
    FatArrow,
    Arrow,
    Question,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,

    Eof,
}

impl TokenKind {
    pub fn is_attr(self) -> bool {
        matches!(
            self,
            TokenKind::AtDerive
                | TokenKind::AtBits
                | TokenKind::AtTest
                | TokenKind::AtFuel
                | TokenKind::AtTrusted
                | TokenKind::AtAffine
        )
    }

    pub fn is_at_fn(self) -> bool {
        matches!(
            self,
            TokenKind::AtWrapAdd
                | TokenKind::AtWrapSub
                | TokenKind::AtWrapMul
                | TokenKind::AtWrapShl
                | TokenKind::AtSatAdd
                | TokenKind::AtSatSub
                | TokenKind::AtSatMul
                | TokenKind::AtBitcast
                | TokenKind::AtSizeOf
                | TokenKind::AtAlignOf
        )
    }

    pub fn is_reducer(self) -> bool {
        matches!(self, TokenKind::AtSum | TokenKind::AtCount)
    }

    pub fn is_assign_op(self) -> bool {
        matches!(
            self,
            TokenKind::Eq
                | TokenKind::PlusEq
                | TokenKind::MinusEq
                | TokenKind::StarEq
                | TokenKind::SlashEq
                | TokenKind::PercentEq
                | TokenKind::AmpEq
                | TokenKind::PipeEq
                | TokenKind::CaretEq
                | TokenKind::ShlEq
                | TokenKind::ShrEq
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TokenKind::KwUse => "use",
            TokenKind::KwPub => "pub",
            TokenKind::KwFn => "fn",
            TokenKind::KwStruct => "struct",
            TokenKind::KwEnum => "enum",
            TokenKind::KwTrait => "trait",
            TokenKind::KwImpl => "impl",
            TokenKind::KwType => "type",
            TokenKind::KwConst => "const",
            TokenKind::KwComptime => "comptime",
            TokenKind::KwLinear => "linear",
            TokenKind::KwView => "view",
            TokenKind::KwLet => "let",
            TokenKind::KwVar => "var",
            TokenKind::KwIf => "if",
            TokenKind::KwElse => "else",
            TokenKind::KwMatch => "match",
            TokenKind::KwFor => "for",
            TokenKind::KwIn => "in",
            TokenKind::KwWhile => "while",
            TokenKind::KwBound => "bound",
            TokenKind::KwBreak => "break",
            TokenKind::KwContinue => "continue",
            TokenKind::KwReturn => "return",
            TokenKind::KwTry => "try",
            TokenKind::KwFail => "fail",
            TokenKind::KwDefer => "defer",
            TokenKind::KwErrdefer => "errdefer",
            TokenKind::KwInout => "inout",
            TokenKind::KwTake => "take",
            TokenKind::KwCopy => "copy",
            TokenKind::KwFrom => "from",
            TokenKind::KwWith => "with",
            TokenKind::KwCap => "cap",
            TokenKind::KwScope => "scope",
            TokenKind::KwSpawn => "spawn",
            TokenKind::KwJoin => "join",
            TokenKind::KwRequires => "requires",
            TokenKind::KwEnsures => "ensures",
            TokenKind::KwErr => "err",
            TokenKind::KwInvariant => "invariant",
            TokenKind::KwDecreases => "decreases",
            TokenKind::KwAssert => "assert",
            TokenKind::KwWhere => "where",
            TokenKind::KwForall => "forall",
            TokenKind::KwExists => "exists",
            TokenKind::KwGhost => "ghost",
            TokenKind::KwLemma => "lemma",
            TokenKind::KwTrue => "true",
            TokenKind::KwFalse => "false",
            TokenKind::AtDerive => "@derive",
            TokenKind::AtBits => "@bits",
            TokenKind::AtTest => "@test",
            TokenKind::AtFuel => "@fuel",
            TokenKind::AtTrusted => "@trusted",
            TokenKind::AtAffine => "@affine",
            TokenKind::AtSum => "@sum",
            TokenKind::AtCount => "@count",
            TokenKind::AtWrapAdd => "@wrap_add",
            TokenKind::AtWrapSub => "@wrap_sub",
            TokenKind::AtWrapMul => "@wrap_mul",
            TokenKind::AtWrapShl => "@wrap_shl",
            TokenKind::AtSatAdd => "@sat_add",
            TokenKind::AtSatSub => "@sat_sub",
            TokenKind::AtSatMul => "@sat_mul",
            TokenKind::AtBitcast => "@bitcast",
            TokenKind::AtSizeOf => "@size_of",
            TokenKind::AtAlignOf => "@align_of",
            TokenKind::Ident => "identifier",
            TokenKind::Underscore => "_",
            TokenKind::IntLit => "integer literal",
            TokenKind::FloatLit => "float literal",
            TokenKind::CharLit => "char literal",
            TokenKind::StrLit => "string literal",
            TokenKind::ByteStrLit => "byte string literal",
            TokenKind::Plus => "+",
            TokenKind::Minus => "-",
            TokenKind::Star => "*",
            TokenKind::Slash => "/",
            TokenKind::Percent => "%",
            TokenKind::Amp => "&",
            TokenKind::Pipe => "|",
            TokenKind::Caret => "^",
            TokenKind::Tilde => "~",
            TokenKind::Shl => "<<",
            TokenKind::Shr => ">>",
            TokenKind::EqEq => "==",
            TokenKind::Ne => "!=",
            TokenKind::Lt => "<",
            TokenKind::Le => "<=",
            TokenKind::Gt => ">",
            TokenKind::Ge => ">=",
            TokenKind::AndAnd => "&&",
            TokenKind::OrOr => "||",
            TokenKind::Bang => "!",
            TokenKind::Imply => "==>",
            TokenKind::Eq => "=",
            TokenKind::PlusEq => "+=",
            TokenKind::MinusEq => "-=",
            TokenKind::StarEq => "*=",
            TokenKind::SlashEq => "/=",
            TokenKind::PercentEq => "%=",
            TokenKind::AmpEq => "&=",
            TokenKind::PipeEq => "|=",
            TokenKind::CaretEq => "^=",
            TokenKind::ShlEq => "<<=",
            TokenKind::ShrEq => ">>=",
            TokenKind::Dot => ".",
            TokenKind::DotDot => "..",
            TokenKind::DotDotEq => "..=",
            TokenKind::Comma => ",",
            TokenKind::Colon => ":",
            TokenKind::Semi => ";",
            TokenKind::FatArrow => "=>",
            TokenKind::Arrow => "->",
            TokenKind::Question => "?",
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::LBracket => "[",
            TokenKind::RBracket => "]",
            TokenKind::LBrace => "{",
            TokenKind::RBrace => "}",
            TokenKind::Eof => "end of input",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Zero-copy UTF-8 streaming lexer for BiggerLang v0.1.
pub fn lex(source: &str, file: FileId) -> Result<Vec<Token>, Diagnostic> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut tokens = Vec::with_capacity(len / 4 + 8);

    while i < len {
        let b = bytes[i];
        // Whitespace is trivia (no ASI).
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C) {
            i += 1;
            continue;
        }
        // Line comments (`//` and `///`).
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Banned block comments `/*`.
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            return Err(Diagnostic::new(
                "L001",
                Span::new(file, i as u32, (i + 2) as u32),
                "forbidden token '/*' (block comments are banned; use '//')",
            ));
        }

        let start = i;

        // Byte string literal `b"..."`.
        if b == b'b' && i + 1 < len && bytes[i + 1] == b'"' {
            let end = lex_quoted(source, file, i, b'"', true)?;
            tokens.push(Token {
                kind: TokenKind::ByteStrLit,
                span: Span::new(file, start as u32, end as u32),
            });
            i = end;
            continue;
        }

        // String or char literal.
        if b == b'"' || b == b'\'' {
            let end = lex_quoted(source, file, i, b, false)?;
            tokens.push(Token {
                kind: if b == b'"' {
                    TokenKind::StrLit
                } else {
                    TokenKind::CharLit
                },
                span: Span::new(file, start as u32, end as u32),
            });
            i = end;
            continue;
        }

        // Numeric literal.
        if b.is_ascii_digit() {
            let (kind, end) = lex_number(bytes, file, i)?;
            tokens.push(Token {
                kind,
                span: Span::new(file, start as u32, end as u32),
            });
            i = end;
            continue;
        }

        // Closed @-token set (§2.2).
        if b == b'@' {
            let mut end = i + 1;
            if end < len && bytes[end].is_ascii_alphabetic() {
                end += 1;
                while end < len && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                    end += 1;
                }
            }
            let text = &source[start..end];
            let kind = match_at_name(text).ok_or_else(|| {
                Diagnostic::new(
                    "L004",
                    Span::new(file, start as u32, end as u32),
                    format!("unknown @ token '{text}'"),
                )
            })?;
            tokens.push(Token {
                kind,
                span: Span::new(file, start as u32, end as u32),
            });
            i = end;
            continue;
        }

        // Identifiers & 50 reserved keywords.
        if b.is_ascii_alphabetic() || b == b'_' {
            let mut end = i + 1;
            while end < len && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            let text = &source[start..end];
            let kind = if text == "_" {
                TokenKind::Underscore
            } else {
                match_keyword(text).unwrap_or(TokenKind::Ident)
            };
            tokens.push(Token {
                kind,
                span: Span::new(file, start as u32, end as u32),
            });
            i = end;
            continue;
        }

        // Punctuation & operators (maximal munch) + banned tokens.
        let (kind, tok_len) = match_punct(bytes, i, file)?;
        tokens.push(Token {
            kind,
            span: Span::new(file, start as u32, (start + tok_len) as u32),
        });
        i += tok_len;
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(file, len as u32, len as u32),
    });
    Ok(tokens)
}

fn lex_digits(
    bytes: &[u8],
    file: FileId,
    start: usize,
    pred: impl Fn(u8) -> bool,
) -> Result<usize, Diagnostic> {
    let mut pos = start;
    while pos < bytes.len() && (pred(bytes[pos]) || bytes[pos] == b'_') {
        if bytes[pos] == b'_'
            && (pos == start || pos + 1 == bytes.len() || !pred(bytes[pos + 1]))
        {
            return Err(Diagnostic::new(
                "L003",
                Span::new(file, pos as u32, (pos + 1) as u32),
                "numeric separators must occur between digits",
            ));
        }
        pos += 1;
    }
    if pos == start {
        return Err(Diagnostic::new(
            "L003",
            Span::new(file, pos as u32, (pos + 1).min(bytes.len()) as u32),
            "expected digits in numeric literal",
        ));
    }
    Ok(pos)
}

fn lex_number(bytes: &[u8], file: FileId, start: usize) -> Result<(TokenKind, usize), Diagnostic> {
    let len = bytes.len();
    let mut kind = TokenKind::IntLit;
    let mut end = if start + 1 < len && bytes[start] == b'0' && bytes[start + 1] == b'x' {
        lex_digits(bytes, file, start + 2, |c| c.is_ascii_hexdigit())?
    } else if start + 1 < len && bytes[start] == b'0' && bytes[start + 1] == b'b' {
        lex_digits(bytes, file, start + 2, |c| c == b'0' || c == b'1')?
    } else {
        let mut p = lex_digits(bytes, file, start, |c| c.is_ascii_digit())?;
        // Float requires a digit immediately after `.` so `0..n` and `xs.len` never lex as floats.
        if p + 1 < len && bytes[p] == b'.' && bytes[p + 1].is_ascii_digit() {
            kind = TokenKind::FloatLit;
            p = lex_digits(bytes, file, p + 1, |c| c.is_ascii_digit())?;
        }
        if p < len && (bytes[p] == b'e' || bytes[p] == b'E') {
            p += 1;
            if p < len && (bytes[p] == b'+' || bytes[p] == b'-') {
                p += 1;
            }
            kind = TokenKind::FloatLit;
            p = lex_digits(bytes, file, p, |c| c.is_ascii_digit())?;
        }
        p
    };

    if end < len && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        let bad_end = end + 1;
        return Err(Diagnostic::new(
            "L003",
            Span::new(file, end as u32, bad_end as u32),
            "invalid digit or suffix in numeric literal (literals have no type suffixes)",
        ));
    }
    let _ = &mut end;
    Ok((kind, end))
}

fn lex_quoted(
    source: &str,
    file: FileId,
    start: usize,
    quote: u8,
    byte_string: bool,
) -> Result<usize, Diagnostic> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut pos = start + if byte_string { 2 } else { 1 };
    let mut units = 0usize;

    while pos < len && bytes[pos] != quote && bytes[pos] != b'\n' && bytes[pos] != b'\r' {
        units += 1;
        if bytes[pos] != b'\\' {
            let ch = source[pos..].chars().next().unwrap();
            if byte_string && !(0x20..=0x7E).contains(&(ch as u32)) {
                return Err(Diagnostic::new(
                    "L001",
                    Span::new(file, pos as u32, (pos + ch.len_utf8()) as u32),
                    "non-printable or non-ASCII character in byte string",
                ));
            }
            pos += ch.len_utf8();
            continue;
        }
        pos += 1;
        if pos >= len {
            return Err(Diagnostic::new(
                "L001",
                Span::new(file, start as u32, pos as u32),
                "unterminated escape sequence",
            ));
        }
        match bytes[pos] {
            b'n' | b'r' | b't' | b'0' | b'\\' | b'\'' | b'"' => {
                pos += 1;
            }
            b'x' => {
                if pos + 2 < len
                    && bytes[pos + 1].is_ascii_hexdigit()
                    && bytes[pos + 2].is_ascii_hexdigit()
                {
                    pos += 3;
                } else {
                    return Err(Diagnostic::new(
                        "L001",
                        Span::new(file, (pos - 1) as u32, (pos + 1).min(len) as u32),
                        "invalid hex escape",
                    ));
                }
            }
            b'u' if !byte_string && pos + 1 < len && bytes[pos + 1] == b'{' => {
                let hex_start = pos + 2;
                let mut h = hex_start;
                while h < len && bytes[h].is_ascii_hexdigit() {
                    h += 1;
                }
                if h > hex_start && h < len && bytes[h] == b'}' {
                    pos = h + 1;
                } else {
                    return Err(Diagnostic::new(
                        "L001",
                        Span::new(file, (pos - 1) as u32, h.min(len) as u32),
                        "invalid unicode escape",
                    ));
                }
            }
            _ => {
                return Err(Diagnostic::new(
                    "L001",
                    Span::new(file, (pos - 1) as u32, (pos + 1) as u32),
                    "invalid escape sequence",
                ));
            }
        }
    }

    if pos >= len || bytes[pos] != quote {
        return Err(Diagnostic::new(
            "L001",
            Span::new(file, start as u32, pos as u32),
            "unterminated literal",
        ));
    }
    if quote == b'\'' && units != 1 {
        return Err(Diagnostic::new(
            "L001",
            Span::new(file, start as u32, (pos + 1) as u32),
            "character literal must contain exactly one character or escape",
        ));
    }
    Ok(pos + 1)
}

fn match_punct(bytes: &[u8], i: usize, file: FileId) -> Result<(TokenKind, usize), Diagnostic> {
    let rest = &bytes[i..];
    // 3-character tokens first.
    if rest.len() >= 3 {
        match &rest[..3] {
            b"==>" => return Ok((TokenKind::Imply, 3)),
            b"<<=" => return Ok((TokenKind::ShlEq, 3)),
            b">>=" => return Ok((TokenKind::ShrEq, 3)),
            b"..=" => return Ok((TokenKind::DotDotEq, 3)),
            _ => {}
        }
    }
    // 2-character tokens (including banned tokens).
    if rest.len() >= 2 {
        match &rest[..2] {
            b"+%" => {
                return Err(Diagnostic::new(
                    "L010",
                    Span::new(file, i as u32, (i + 2) as u32),
                    "forbidden token '+%' (use '@wrap_add(a, b)')",
                )
                .with_fix(FixHint::new("replace", "@wrap_add(a, b)")));
            }
            b"-%" => {
                return Err(Diagnostic::new(
                    "L010",
                    Span::new(file, i as u32, (i + 2) as u32),
                    "forbidden token '-%' (use '@wrap_sub(a, b)')",
                )
                .with_fix(FixHint::new("replace", "@wrap_sub(a, b)")));
            }
            b"*%" => {
                return Err(Diagnostic::new(
                    "L010",
                    Span::new(file, i as u32, (i + 2) as u32),
                    "forbidden token '*%' (use '@wrap_mul(a, b)')",
                )
                .with_fix(FixHint::new("replace", "@wrap_mul(a, b)")));
            }
            b"::" => {
                return Err(Diagnostic::new(
                    "L001",
                    Span::new(file, i as u32, (i + 2) as u32),
                    "forbidden token '::' (use '.' for paths)",
                ));
            }
            b":=" => {
                return Err(Diagnostic::new(
                    "L001",
                    Span::new(file, i as u32, (i + 2) as u32),
                    "forbidden token ':=' (use 'let' or 'var')",
                ));
            }
            b"<<" => return Ok((TokenKind::Shl, 2)),
            b">>" => return Ok((TokenKind::Shr, 2)),
            b"==" => return Ok((TokenKind::EqEq, 2)),
            b"!=" => return Ok((TokenKind::Ne, 2)),
            b"<=" => return Ok((TokenKind::Le, 2)),
            b">=" => return Ok((TokenKind::Ge, 2)),
            b"&&" => return Ok((TokenKind::AndAnd, 2)),
            b"||" => return Ok((TokenKind::OrOr, 2)),
            b"+=" => return Ok((TokenKind::PlusEq, 2)),
            b"-=" => return Ok((TokenKind::MinusEq, 2)),
            b"*=" => return Ok((TokenKind::StarEq, 2)),
            b"/=" => return Ok((TokenKind::SlashEq, 2)),
            b"%=" => return Ok((TokenKind::PercentEq, 2)),
            b"&=" => return Ok((TokenKind::AmpEq, 2)),
            b"|=" => return Ok((TokenKind::PipeEq, 2)),
            b"^=" => return Ok((TokenKind::CaretEq, 2)),
            b".." => return Ok((TokenKind::DotDot, 2)),
            b"=>" => return Ok((TokenKind::FatArrow, 2)),
            b"->" => return Ok((TokenKind::Arrow, 2)),
            _ => {}
        }
    }
    // 1-character tokens.
    let kind = match rest[0] {
        b'+' => TokenKind::Plus,
        b'-' => TokenKind::Minus,
        b'*' => TokenKind::Star,
        b'/' => TokenKind::Slash,
        b'%' => TokenKind::Percent,
        b'&' => TokenKind::Amp,
        b'|' => TokenKind::Pipe,
        b'^' => TokenKind::Caret,
        b'~' => TokenKind::Tilde,
        b'<' => TokenKind::Lt,
        b'>' => TokenKind::Gt,
        b'!' => TokenKind::Bang,
        b'=' => TokenKind::Eq,
        b'.' => TokenKind::Dot,
        b',' => TokenKind::Comma,
        b':' => TokenKind::Colon,
        b';' => TokenKind::Semi,
        b'?' => TokenKind::Question,
        b'(' => TokenKind::LParen,
        b')' => TokenKind::RParen,
        b'[' => TokenKind::LBracket,
        b']' => TokenKind::RBracket,
        b'{' => TokenKind::LBrace,
        b'}' => TokenKind::RBrace,
        other => {
            return Err(Diagnostic::new(
                "L001",
                Span::new(file, i as u32, (i + 1) as u32),
                format!("unexpected character '{}'", other as char),
            ));
        }
    };
    Ok((kind, 1))
}

fn match_keyword(s: &str) -> Option<TokenKind> {
    Some(match s {
        "use" => TokenKind::KwUse,
        "pub" => TokenKind::KwPub,
        "fn" => TokenKind::KwFn,
        "struct" => TokenKind::KwStruct,
        "enum" => TokenKind::KwEnum,
        "trait" => TokenKind::KwTrait,
        "impl" => TokenKind::KwImpl,
        "type" => TokenKind::KwType,
        "const" => TokenKind::KwConst,
        "comptime" => TokenKind::KwComptime,
        "linear" => TokenKind::KwLinear,
        "view" => TokenKind::KwView,
        "let" => TokenKind::KwLet,
        "var" => TokenKind::KwVar,
        "if" => TokenKind::KwIf,
        "else" => TokenKind::KwElse,
        "match" => TokenKind::KwMatch,
        "for" => TokenKind::KwFor,
        "in" => TokenKind::KwIn,
        "while" => TokenKind::KwWhile,
        "bound" => TokenKind::KwBound,
        "break" => TokenKind::KwBreak,
        "continue" => TokenKind::KwContinue,
        "return" => TokenKind::KwReturn,
        "try" => TokenKind::KwTry,
        "fail" => TokenKind::KwFail,
        "defer" => TokenKind::KwDefer,
        "errdefer" => TokenKind::KwErrdefer,
        "inout" => TokenKind::KwInout,
        "take" => TokenKind::KwTake,
        "copy" => TokenKind::KwCopy,
        "from" => TokenKind::KwFrom,
        "with" => TokenKind::KwWith,
        "cap" => TokenKind::KwCap,
        "scope" => TokenKind::KwScope,
        "spawn" => TokenKind::KwSpawn,
        "join" => TokenKind::KwJoin,
        "requires" => TokenKind::KwRequires,
        "ensures" => TokenKind::KwEnsures,
        "err" => TokenKind::KwErr,
        "invariant" => TokenKind::KwInvariant,
        "decreases" => TokenKind::KwDecreases,
        "assert" => TokenKind::KwAssert,
        "where" => TokenKind::KwWhere,
        "forall" => TokenKind::KwForall,
        "exists" => TokenKind::KwExists,
        "ghost" => TokenKind::KwGhost,
        "lemma" => TokenKind::KwLemma,
        "true" => TokenKind::KwTrue,
        "false" => TokenKind::KwFalse,
        _ => return None,
    })
}

fn match_at_name(s: &str) -> Option<TokenKind> {
    Some(match s {
        "@derive" => TokenKind::AtDerive,
        "@bits" => TokenKind::AtBits,
        "@test" => TokenKind::AtTest,
        "@fuel" => TokenKind::AtFuel,
        "@trusted" => TokenKind::AtTrusted,
        "@affine" => TokenKind::AtAffine,
        "@sum" => TokenKind::AtSum,
        "@count" => TokenKind::AtCount,
        "@wrap_add" => TokenKind::AtWrapAdd,
        "@wrap_sub" => TokenKind::AtWrapSub,
        "@wrap_mul" => TokenKind::AtWrapMul,
        "@wrap_shl" => TokenKind::AtWrapShl,
        "@sat_add" => TokenKind::AtSatAdd,
        "@sat_sub" => TokenKind::AtSatSub,
        "@sat_mul" => TokenKind::AtSatMul,
        "@bitcast" => TokenKind::AtBitcast,
        "@size_of" => TokenKind::AtSizeOf,
        "@align_of" => TokenKind::AtAlignOf,
        _ => return None,
    })
}

/// Parse a BiggerLang integer literal text into `u128`.
pub fn parse_int_literal(text: &str) -> Result<u128, String> {
    let cleaned: String = text.chars().filter(|&c| c != '_').collect();
    if let Some(hex) = cleaned.strip_prefix("0x") {
        u128::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else if let Some(bin) = cleaned.strip_prefix("0b") {
        u128::from_str_radix(bin, 2).map_err(|e| e.to_string())
    } else {
        cleaned.parse::<u128>().map_err(|e| e.to_string())
    }
}

/// Decode a BiggerLang string or char literal (stripping surrounding quotes).
pub fn unescape_str(raw: &str) -> Result<String, String> {
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('\'') => out.push('\''),
            Some('"') => out.push('"'),
            Some('x') => {
                let h1 = chars.next().ok_or("bad hex")?;
                let h2 = chars.next().ok_or("bad hex")?;
                let mut hex = String::with_capacity(2);
                hex.push(h1);
                hex.push(h2);
                let byte = u8::from_str_radix(&hex, 16).map_err(|e| e.to_string())?;
                out.push(byte as char);
            }
            Some('u') => {
                if chars.next() != Some('{') {
                    return Err("bad unicode".into());
                }
                let mut hex = String::new();
                while let Some(&hc) = chars.peek() {
                    if hc == '}' {
                        chars.next();
                        break;
                    }
                    hex.push(hc);
                    chars.next();
                }
                let cp = u32::from_str_radix(&hex, 16).map_err(|e| e.to_string())?;
                let ch = char::from_u32(cp).ok_or("invalid unicode scalar")?;
                out.push(ch);
            }
            _ => return Err("bad escape".into()),
        }
    }
    Ok(out)
}

/// Decode a BiggerLang byte string literal `b"..."`.
pub fn unescape_bytes(raw: &str) -> Result<Vec<u8>, String> {
    let inner = &raw[2..raw.len() - 1];
    let mut out = Vec::with_capacity(inner.len());
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        i += 1;
        match bytes.get(i).copied() {
            Some(b'n') => {
                out.push(b'\n');
                i += 1;
            }
            Some(b'r') => {
                out.push(b'\r');
                i += 1;
            }
            Some(b't') => {
                out.push(b'\t');
                i += 1;
            }
            Some(b'0') => {
                out.push(0);
                i += 1;
            }
            Some(b'\\') => {
                out.push(b'\\');
                i += 1;
            }
            Some(b'\'') => {
                out.push(b'\'');
                i += 1;
            }
            Some(b'"') => {
                out.push(b'"');
                i += 1;
            }
            Some(b'x') => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).map_err(|e| e.to_string())?;
                let b = u8::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
                out.push(b);
                i += 3;
            }
            _ => return Err("bad byte escape".into()),
        }
    }
    Ok(out)
}
