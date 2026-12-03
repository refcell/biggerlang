#!/usr/bin/env python3
"""Check BiggerLang §2–3 syntax in Markdown. No name resolution or type checking."""

import argparse
import re
import sys
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path


KEYWORDS = frozenset("""
    use pub fn struct enum trait impl type const comptime linear view let var if else
    match for in while bound break continue return try fail defer errdefer inout take
    copy from with cap scope spawn join requires ensures err invariant decreases
    assert where forall exists ghost lemma true false
""".split())
ATTRIBUTES = frozenset("@derive @bits @test @fuel @trusted @affine".split())
REDUCERS = frozenset({"@sum", "@count"})
AT_FUNCTIONS = frozenset("""
    @wrap_add @wrap_sub @wrap_mul @wrap_shl @sat_add @sat_sub @sat_mul
    @bitcast @size_of @align_of
""".split())
AT_NAMES = ATTRIBUTES | REDUCERS | AT_FUNCTIONS
PUNCT = frozenset("""
    + - * / % & | ^ ~ << >> == != < <= > >= && || ! ==> = += -= *= /= %= &= |= ^=
    <<= >>= . .. ..= , : ; => -> ? ( ) [ ] { }
""".split())
BANNED = frozenset({"+%", "-%", "*%", "/*", "::", ":="})
PUNCT_RE = re.compile("|".join(map(re.escape, sorted(PUNCT | BANNED, key=lambda s: (-len(s), s)))))
IDENT_RE = re.compile(r"[A-Za-z_][A-Za-z_0-9]*")
AT_RE = re.compile(r"@[A-Za-z][A-Za-z_0-9]*")
DIGITS = "0123456789"
HEX = DIGITS + "abcdefABCDEF"


@dataclass(frozen=True)
class Token:
    kind: str
    text: str
    line: int
    column: int


class Diagnostic(Exception):
    def __init__(self, code, token, message):
        super().__init__(message)
        self.code = code
        self.token = token


class Lexer:
    def __init__(self, source, first_line=1):
        self.source = source
        self.i = 0
        self.line = first_line
        self.column = 1

    def advance(self, end):
        text = self.source[self.i:end]
        lines = text.count("\n")
        self.line += lines
        self.column = len(text.rsplit("\n", 1)[-1]) + 1 if lines else self.column + len(text)
        self.i = end

    def error(self, code, message, at=None):
        column = self.column if at is None else self.column + at - self.i
        raise Diagnostic(code, Token("", "", self.line, column), message)

    def digits(self, pos, alphabet):
        start = pos
        s = self.source
        while pos < len(s) and s[pos] in alphabet + "_":
            if s[pos] == "_" and (pos == start or pos + 1 == len(s) or s[pos + 1] not in alphabet):
                self.error("L003", "numeric separators must occur between digits", pos)
            pos += 1
        if pos == start:
            self.error("L003", "expected digits in numeric literal", pos)
        return pos

    def number(self):
        s, i = self.source, self.i
        kind = "IntLit"
        if s.startswith(("0x", "0b"), i):
            end = self.digits(i + 2, HEX if s[i + 1] == "x" else "01")
        else:
            end = self.digits(i, DIGITS)
            # The next two characters must be a decimal point and a digit.
            if end + 1 < len(s) and s[end] == "." and s[end + 1] in DIGITS:
                kind, end = "FloatLit", self.digits(end + 1, DIGITS)
            if end < len(s) and s[end] in "eE":
                end += 1
                if end < len(s) and s[end] in "+-":
                    end += 1
                kind, end = "FloatLit", self.digits(end, DIGITS)
        if end < len(s) and (IDENT_RE.match(s, end) or s[end] in DIGITS):
            self.error("L003", "invalid digit or suffix in numeric literal", end)
        return kind, end

    def quoted(self, quote, byte_string):
        s = self.source
        pos = self.i + (2 if byte_string else 1)
        units = 0
        while pos < len(s) and s[pos] not in (quote, "\n", "\r"):
            units += 1
            c = s[pos]
            pos += 1
            if c != "\\":
                if byte_string and not c.isascii():
                    self.error("L001", "non-ASCII character in byte string", pos - 1)
                continue
            if pos == len(s):
                self.error("L001", "unterminated escape", pos)
            esc = s[pos]
            pos += 1
            if esc in "nrt0\\'\"":
                continue
            if esc == "x" and len(s[pos:pos + 2]) == 2 and all(c in HEX for c in s[pos:pos + 2]):
                pos += 2
                continue
            if esc == "u" and not byte_string and pos < len(s) and s[pos] == "{":
                start = pos = pos + 1
                while pos < len(s) and s[pos] in HEX:
                    pos += 1
                if pos > start and pos < len(s) and s[pos] == "}":
                    pos += 1
                    continue
            self.error("L001", "invalid escape", pos - 1)
        if pos == len(s) or s[pos] != quote:
            self.error("L001", "unterminated literal")
        if quote == "'" and units != 1:
            self.error("L001", "character literal must contain exactly one character or escape")
        return pos + 1

    def tokens(self):
        s = self.source
        while self.i < len(s):
            i = self.i
            c = s[i]
            if c in " \t\r\n\v\f":
                self.advance(i + 1)
                continue
            if s.startswith("//", i):  # Includes /// doc comments.
                end = s.find("\n", i + 2)
                self.advance(len(s) if end < 0 else end)
                continue
            if s.startswith('b"', i):
                kind, end = "ByteStrLit", self.quoted('"', True)
            elif c in "\"'":
                kind, end = ("StrLit" if c == '"' else "CharLit"), self.quoted(c, False)
            elif c in DIGITS:
                kind, end = self.number()
            elif c == "@":
                match = AT_RE.match(s, i)
                if not match or match[0] not in AT_NAMES:
                    self.error("L004", f"unknown @ token {match[0] if match else '@'!r}")
                kind, end = match[0], match.end()
            elif match := IDENT_RE.match(s, i):
                word = match[0]
                kind, end = (word if word in KEYWORDS or word == "_" else "Ident"), match.end()
            elif match := PUNCT_RE.match(s, i):
                kind, end = match[0], match.end()
                if kind in BANNED:
                    code = "L010" if kind in {"+%", "-%", "*%"} else "L001"
                    self.error(code, f"forbidden token {kind!r}")
            else:
                self.error("L001", f"unexpected character {c!r}")
            yield Token(kind, s[i:end], self.line, self.column)
            self.advance(end)
        yield Token("EOF", "", self.line, self.column)


@dataclass(frozen=True)
class Node:
    kind: str
    parts: tuple


def node(kind, *parts):
    return Node(kind, parts)


MODES = frozenset({"inout", "take", "cap"})
RETURN_MODES = MODES - {"take"}
CMP = frozenset({"==", "!=", "<", "<=", ">", ">="})
SHIFT = frozenset({"<<", ">>"})
ADD = frozenset({"+", "-"})
MUL = frozenset({"*", "/", "%"})
BIT = frozenset({"&", "|", "^"})
LOGIC = frozenset({"&&", "||"})
EXPR_CONTINUATION = CMP | SHIFT | ADD | MUL | BIT | LOGIC | {"==>", ".", "(", "["}
ASSIGN = frozenset("= += -= *= /= %= &= |= ^= <<= >>=".split())
LIT_PAT = frozenset({"IntLit", "CharLit", "StrLit", "ByteStrLit", "true", "false", "-"})
LITERAL = (LIT_PAT - {"-"}) | {"FloatLit"}
PAT_START = LIT_PAT | {"_", ".", "Ident"}
UNARY = frozenset({"-", "!", "~", "try", "copy"})
EXPR_START = LITERAL | UNARY | AT_FUNCTIONS | REDUCERS | {
    "Ident", ".", "(", "[", "if", "match", "forall", "exists",
}
TYPE_START = frozenset({"?", "[", "Ident"})
TARG_START = TYPE_START | {"IntLit", "CharLit", "true", "false", "-", "("}
JUMPS = frozenset({"return", "fail", "break", "continue"})
STMT_START = JUMPS | {
    "let", "var", "ghost", "if", "match", "{", "while", "for", "with", "scope",
    "assert", "defer", "errdefer",
}
ITEM_START = ATTRIBUTES | {
    "pub", "use", "const", "type", "struct", "linear", "view", "enum", "trait",
    "impl", "cap", "fn", "lemma", "comptime", "ghost",
}
CONTEXTUAL = {
    "result": {"ensures"}, "error": {"ensures err"},
    "old": {"ensures", "ensures err", "loop invariant"},
}


class Parser:
    """Predictive descent: only the current token determines the next production."""

    def __init__(self, tokens, *, std=False):
        self.tokens = iter(tokens)
        self.token = next(self.tokens)
        self.std = std
        self.depth = 0
        self.loop_depth = 0
        self.defer_depth = 0
        self.fallible = False
        self.clause = None
        self.assert_depth = 0

    @property
    def kind(self):
        return self.token.kind

    def error(self, message, code="P001", token=None):
        if self.kind == "err" and self.clause == "ensures err" and code == "P001":
            message, code = "use 'error' for the failure value in 'ensures err'", "P031"
        raise Diagnostic(code, token or self.token, message)

    def take(self):
        token = self.token
        if token.kind in {"(", "[", "{"}:
            self.depth += 1
            self.check_depth()
        elif token.kind in {")", "]", "}"}:
            self.depth -= 1
        if token.kind != "EOF":
            self.token = next(self.tokens)
        return token

    def check_depth(self):
        if self.depth > 128:
            self.error("nesting depth exceeds 128", "P090")

    @contextmanager
    def nested(self):
        # Recursive grammar edges without delimiters also consume the nesting budget.
        self.depth += 1
        self.check_depth()
        try:
            yield
        finally:
            self.depth -= 1

    @contextmanager
    def context(self, name, value):
        saved = getattr(self, name)
        setattr(self, name, value)
        try:
            yield
        finally:
            setattr(self, name, saved)

    def accept(self, kind):
        if self.kind == kind:
            return self.take()
        return None

    def expect(self, kind):
        if self.kind != kind:
            self.error(f"expected {kind!r}, found {self.token.text or 'end of input'!r}")
        return self.take()

    def ident(self):
        token = self.expect("Ident")
        if token.text in CONTEXTUAL and (self.clause not in CONTEXTUAL[token.text]
                                         or token.text == "old" and self.assert_depth):
            self.error(f"W4: {token.text!r} is not available here", token=token)
        return token

    def list_of(self, parse, starts, *, optional=False):
        if optional and self.kind not in starts:
            return ()
        parts = [parse()]
        while self.accept(",") and self.kind in starts:
            parts.append(parse())
        return tuple(parts)

    def file(self):
        items = []
        while self.kind != "EOF":
            items.append(self.item())
        self.expect("EOF")
        return Node("File", tuple(items))

    def fragment(self):
        # Ghost is the one shared prefix between declaration and statement fragments.
        if ghost := self.accept("ghost"):
            if self.kind in {"let", "var"}:
                tree = self.stmts("EOF", [node("Ghost", ghost, self.binding())])
            else:
                tree = node("File", self.fn_item("ghost fn", "file"), *self.file().parts)
        elif self.kind in ITEM_START:
            tree = self.file()
        elif self.kind in {"if", "match"}:
            # A single expression fragment can begin with the same prefix as a
            # statement. Prefer the expression interpretation on a continuation,
            # unless an if without else has already forced the statement form.
            start = self.token
            prefix = self.non_expr_stmt()
            expr_prefix = self.as_if_expr(prefix) if prefix.kind == "IfStmt" else prefix
            if expr_prefix is not None and self.kind in EXPR_CONTINUATION:
                parts = []
                if self.finish_expr_stmt(start, self.expr(prefix=expr_prefix), "EOF", parts):
                    tree = Node("Block", tuple(parts))
                else:
                    tree = self.stmts("EOF", parts)
            else:
                tree = self.stmts("EOF", [prefix])
        else:
            tree = self.stmts("EOF")
        self.expect("EOF")
        return tree

    def item(self):
        # §3.2: attributes attach only at top-level Item boundaries.
        attrs = []
        while self.kind in ATTRIBUTES:
            attr = self.take()
            args = None
            if self.accept("("):
                args = self.list_of(self.attr_arg, {"Ident", "IntLit"})
                self.expect(")")
            attrs.append((attr, args))
        pub = self.accept("pub")
        kind = self.kind
        if kind == "use":
            if pub:
                self.error("W3: use cannot be public", token=pub)
            self.take()
            decl = node("Use", self.path())
            self.expect(";")
        elif kind in {"const", "type"}:
            decl = self.value_decl()
        elif kind in {"struct", "linear", "view", "enum"}:
            decl = self.data_decl()
        elif kind in {"trait", "impl", "cap"}:
            decl = self.container_decl()
        elif kind in {"fn", "lemma", "ghost", "comptime"}:
            if kind in {"ghost", "comptime"}:
                self.take()
                if kind == "comptime" and self.accept("assert"):
                    kind = "comptime assert"
                    decl = node(kind, self.expr())
                    self.expect(";")
                else:
                    kind += " fn"
                    decl = self.fn_item(kind, "file")
            else:
                decl = self.fn_item(kind, "file")
        else:
            self.error("expected a top-level declaration")
        for attr, args in attrs:
            self.check_attribute(attr, args, kind, decl)
        return node("Item", tuple(attrs), pub, decl)

    def attr_arg(self):
        return self.take() if self.kind == "IntLit" else self.ident()

    def check_attribute(self, attr, args, kind, decl):
        spelling = attr.kind
        if spelling in {"@trusted", "@affine"} and not self.std:
            self.error(f"{spelling} is std-only", "K001", attr)
        if spelling == "@derive":
            valid = kind in {"struct", "linear", "view", "enum"} and args and all(
                arg.text in {"Eq", "Ord", "Hash", "Debug"} for arg in args
            )
        elif spelling == "@fuel":
            valid = kind == "ghost fn" and args and len(args) == 1 and args[0].kind == "IntLit"
        elif spelling == "@test":
            valid = kind == "fn" and args is None and all(
                p.parts[0] is not None and p.parts[0].kind == "cap" for p in decl.parts[2]
            )
        elif spelling == "@bits":
            valid = kind in {"fn", "ghost fn", "comptime fn"} and args is None
        else:
            valid = args is None
        if not valid:
            self.error(f"W3: invalid {spelling} attachment or arguments", token=attr)

    def value_decl(self):
        kind, name = self.take().kind, self.ident()
        if kind == "const":
            self.expect(":")
            typ = self.type()
            self.expect("=")
            value = self.expr()
            decl = node("Const", name, typ, value)
        else:
            params = self.tparams()
            self.expect("=")
            typ = self.type()
            refinement = self.expr() if self.accept("where") else None
            decl = node("TypeDecl", name, params, typ, refinement)
        self.expect(";")
        return decl

    def data_decl(self):
        kind = self.take().kind
        if kind in {"linear", "view"}:
            self.expect("struct")
        name, params = self.ident(), self.tparams()
        self.expect("{")
        invariants = []
        if kind == "enum":
            fields = self.list_of(self.variant, {"Ident", ".."}, optional=True)
        else:
            fields = self.list_of(self.field, {"pub", "ghost", "Ident"}, optional=True)
            while self.accept("invariant"):
                invariants.append(self.expr())
                self.expect(";")
        self.expect("}")
        return node(kind, name, params, fields, tuple(invariants))

    def field(self):
        pub, ghost, name = self.accept("pub"), self.accept("ghost"), self.ident()
        self.expect(":")
        typ = self.type()
        where_clause = self.expr() if self.accept("where") else None
        return node("FieldDecl", pub, ghost, name, typ, where_clause)

    def variant(self):
        if self.accept(".."):
            return node("Spread", self.path())
        name, payload = self.ident(), None
        if self.accept("("):
            payload = self.type()
            self.expect(")")
        return node("Variant", name, payload)

    def container_decl(self):
        kind = self.take().kind
        params, target, cap_fields = (), None, ()
        if kind == "impl":
            params, head = self.tparams(), self.nom_type()
            if self.accept("for"):
                target = self.nom_type()
        else:
            head = self.ident()
        self.expect("{")
        if kind == "cap":
            cap_fields = self.list_of(self.cap_field, {"Ident"}, optional=True)
        methods = []
        while self.kind != "}":
            pub = self.accept("pub") if kind == "impl" else None
            if pub and target:
                self.error("W3: a trait impl item cannot be public", token=pub)
            if kind != "cap" and self.accept("ghost"):
                method_kind = "ghost fn"
            elif kind != "cap" and self.kind == "lemma":
                method_kind = "lemma"
            else:
                method_kind = "fn"
            methods.append(node("Member", pub, self.fn_item(method_kind, kind)))
        self.expect("}")
        return node(kind, params, head, target, cap_fields, tuple(methods))

    def cap_field(self):
        name = self.ident()
        self.expect(":")
        return node("CapField", name, self.path())

    def fn_item(self, kind, container):
        self.expect("lemma" if kind == "lemma" else "fn")
        name, tparams = self.ident(), self.tparams()
        self.expect("(")
        params = self.list_of(self.param, MODES | {"Ident"}, optional=True)
        self.expect(")")
        for i, (_, name_token, typ, _) in enumerate(p.parts for p in params):
            if typ is None and (i != 0 or name_token.text != "self"):
                self.error("W1: only a leading self may omit its type", token=name_token)
        ret = None if kind == "lemma" or self.kind != "->" else self.ret_type(params)
        fallible = ret is not None and ret.parts[2].kind == "ErrorUnion"
        with self.context("fallible", fallible):
            clauses = self.clauses(kind)
            if semi := self.accept(";"):
                if container not in {"trait", "cap"}:
                    self.error("W3: bodiless signatures are allowed only in trait and cap", token=semi)
                body = None
            else:
                if container == "trait":
                    self.error("W3: a trait item must be a bodiless signature")
                body = self.block()
        err_roots = set()
        for clause in clauses:
            if clause.kind == "ensures err":
                err_roots.update(free_roots(clause))
        frames = tuple(node("DefaultFailureFrame", p.parts[1]) for p in params
                       if fallible and p.parts[0] and p.parts[0].kind == "inout"
                       and p.parts[1].text not in err_roots)
        return node(kind, name, tparams, params, ret, clauses, frames, body)

    def clauses(self, kind):
        clauses, last = [], -1
        order = {"requires": 0, "ensures": 1, "ensures err": 2, "decreases": 3}
        while self.kind in {"requires", "ensures", "decreases"}:
            token = self.take()
            clause = token.kind
            if clause == "ensures" and self.accept("err"):
                clause = "ensures err"
                if not self.fallible:
                    self.error("W4: ensures err requires a T ! E return type", token=token)
            rank = order[clause]
            if rank < last or last == rank == 3:
                self.error("W2: function clauses are out of order or repeated", token=token)
            if rank == 3 and kind not in {"lemma", "ghost fn"}:
                self.error("W2: function decreases is allowed only on ghost fn and lemma", token=token)
            last = rank
            with self.context("clause", clause):
                clauses.append(node(clause, self.expr(False)))
        return tuple(clauses)

    def tparams(self):
        if not self.accept("["):
            return ()
        params = self.list_of(self.tparam, {"const", "ghost", "Ident"})
        self.expect("]")
        return params

    def tparam(self):
        if self.accept("const"):
            name = self.ident()
            self.expect(":")
            return node("ConstParam", name, self.type())
        if self.accept("ghost"):
            name = self.ident()
            self.expect(":")
            return node("GhostParam", name, self.type())
        name, bounds = self.ident(), []
        if self.accept(":"):
            bounds.append(self.path())
            while self.accept("+"):
                bounds.append(self.path())
        return node("TypeParam", name, tuple(bounds))

    def param(self):
        mode = self.take() if self.kind in MODES else None
        name = self.ident()
        typ = self.type() if self.accept(":") else None
        where_clause = self.expr() if self.accept("where") else None
        return node("Param", mode, name, typ, where_clause)

    def path(self):
        segments = [self.ident()]
        while self.accept("."):
            segments.append(self.ident())
        return Node("Path", tuple(segments))

    def type(self):
        left = self.type_term()
        if self.accept("!"):
            return node("ErrorUnion", left, self.type_term())
        return left

    def type_term(self):
        if self.accept("?"):
            with self.nested():
                return node("OptionType", self.type_term())
        if self.accept("["):
            typ = self.type()
            size = self.expr() if self.accept(";") else None
            self.expect("]")
            return node("ArrayType" if size is not None else "SliceType", typ, size)
        return self.nom_type()

    def nom_type(self):
        path = self.path()
        if self.accept("["):
            args = self.list_of(self.type_arg, TARG_START)
            self.expect("]")
            return node("NomType", path, args)
        return node("NomType", path, ())

    def type_arg(self):
        if self.kind in TYPE_START:
            first = self.type()
            if self.kind in ADD | MUL:
                return self._finish_type_arg_arith(first)
            return first
        if self.accept("("):
            value = self.expr()
            self.expect(")")
            return node("ConstArg", value)
        if self.kind in {"IntLit", "CharLit", "true", "false"}:
            lit = node("Literal", self.take())
            if self.kind in ADD | MUL:
                return self._finish_type_arg_arith(lit)
            return lit
        minus = self.expect("-")
        return node("NegInt", minus, self.expect("IntLit"))

    def _finish_type_arg_arith(self, left):
        while self.kind in MUL:
            op = self.take()
            left = node("Binary", op, left, self.unary(True))
        while self.kind in ADD:
            op = self.take()
            right = self.multiply(self.unary(True), True)
            left = node("Binary", op, left, right)
        return node("ConstArg", left)

    def ret_type(self, params):
        self.expect("->")
        mode = self.take() if self.kind in RETURN_MODES else None
        binder, where_clause = None, None
        if self.accept("("):
            binder = self.ident()
            self.expect(":")
            ok_typ = self.type()
            where_clause = self.expr(False) if self.accept("where") else None
            self.expect(")")
            typ = node("ErrorUnion", ok_typ, self.type_term()) if self.accept("!") else ok_typ
        else:
            typ = self.type()
            where_clause = self.expr(False) if self.accept("where") else None
        origin = self.ident() if self.accept("from") else None
        if origin and not any(p.parts[1].text == origin.text for p in params):
            self.error("return origin must name a parameter", token=origin)
        return node("RetType", mode, binder, typ, where_clause, origin)

    # §3.4: prefix is supplied only by the predictive fragment dispatcher.
    def expr(self, structs=True, prefix=None):
        left = self.logic(structs, prefix)
        if op := self.accept("==>"):
            with self.nested():
                return node("Binary", op, left, self.expr(structs))
        return left

    def logic(self, structs, prefix):
        left = self.cmp(structs, prefix)
        if self.kind in LOGIC:
            kind = self.kind
            while self.kind == kind:
                op = self.take()
                left = node("Binary", op, left, self.cmp(structs, None))
            if self.kind in LOGIC:
                self.error("cannot mix && and || without parentheses", "P012")
        return left

    def cmp(self, structs, prefix):
        left = self.binary(structs, prefix)
        if self.kind in CMP:
            op = self.take()
            left = node("Binary", op, left, self.binary(structs, None))
            if self.kind in CMP:
                self.error("comparisons cannot be chained without parentheses", "P013")
        return left

    def binary(self, structs, prefix):
        left = self.unary(structs) if prefix is None else self.postfix(structs, prefix)
        if self.kind in BIT:
            kind = self.kind
            while self.kind == kind:
                op = self.take()
                left = node("Binary", op, left, self.unary(structs))
        elif self.kind in SHIFT:
            op = self.take()
            left = node("Binary", op, left, self.unary(structs))
        else:
            left = self.multiply(left, structs)
            while self.kind in ADD:
                op = self.take()
                right = self.multiply(self.unary(structs), structs)
                left = node("Binary", op, left, right)
        if self.kind in BIT | SHIFT | MUL | ADD:
            self.error("cannot mix binary operator families or chain shifts without parentheses", "P014")
        return left

    def multiply(self, left, structs):
        while self.kind in MUL:
            op = self.take()
            left = node("Binary", op, left, self.unary(structs))
        return left

    def unary(self, structs):
        if self.kind in UNARY:
            op = self.take()
            if op.kind == "try" and not self.fallible:
                self.error("W4: try requires a T ! E return type", token=op)
            with self.nested():
                return node("Unary", op, self.unary(structs))
        return self.postfix(structs)

    def postfix(self, structs, prefix=None):
        left = self.primary() if prefix is None else prefix
        while self.kind in {".", "(", "["}:
            if self.accept("."):
                left = node("Field", left, self.ident())
            elif self.kind == "(":
                left = node("Call", left, self.args())
            else:
                self.expect("[")
                args = self.list_of(self.index_arg, EXPR_START | {".."})
                if len(args) != 1 and any(a.kind == "OpenRange" for a in args):
                    self.error("W5: an open range must be the sole index argument")
                self.expect("]")
                left = node("Bracket", left, args)
        if structs and self.kind == "{":
            if not is_path(left.parts[0] if left.kind == "Bracket" else left):
                self.error("W1: a struct literal requires a path with at most one bracket suffix")
            self.take()
            fields = self.list_of(self.field_init, {"Ident"}, optional=True)
            self.expect("}")
            return node("StructLit", left, fields)
        return left

    def args(self):
        self.expect("(")
        args = self.list_of(self.arg, MODES | EXPR_START, optional=True)
        self.expect(")")
        return args

    def arg(self):
        mode = self.take() if self.kind in MODES else None
        start = self.token
        value = self.expr()
        if mode and mode.kind == "cap" and not is_path(value):
            self.error("W1: a cap argument must be a path", token=start)
        return node("Arg", mode, value)

    def field_init(self):
        name = self.ident()
        value = self.expr() if self.accept(":") else node("Name", name)
        return node("FieldInit", name, value)

    def index_arg(self):
        if op := self.accept(".."):
            end = self.expr() if self.kind in EXPR_START else None
            return node("OpenRange", None, op, end)
        start = self.expr()
        if op := self.accept("..="):
            return node("Range", start, op, self.expr())
        if op := self.accept(".."):
            end = self.expr() if self.kind in EXPR_START else None
            return node("Range" if end is not None else "OpenRange", start, op, end)
        return start

    def primary(self):
        kind = self.kind
        if kind in LITERAL:
            return node("Literal", self.take())
        if kind == "Ident":
            return node("Name", self.ident())
        if self.accept("."):
            return node("Tag", self.ident())
        if self.accept("("):
            value = self.expr()
            self.expect(")")
            return node("Group", value)
        if kind == "[":
            return self.array_lit()
        if kind == "if":
            return self.if_form(expression=True)
        if kind == "match":
            return self.match_expr()
        if kind in REDUCERS | {"forall", "exists"}:
            return self.quant_or_reduce()
        if kind in AT_FUNCTIONS:
            fn = self.take()
            return node("Intrinsic", fn, self.args())
        self.error(f"expected an expression, found {self.token.text or 'end of input'!r}")

    def array_lit(self):
        self.expect("[")
        parts = []
        if self.kind in EXPR_START:
            first = self.expr()
            if self.accept(";"):
                repeat = self.expr()
                self.expect("]")
                return node("ArrayRepeat", first, repeat)
            parts.append(first)
            if self.accept(",") and self.kind in EXPR_START:
                parts.extend(self.list_of(self.expr, EXPR_START))
        self.expect("]")
        return Node("ArrayLit", tuple(parts))

    def if_form(self, *, expression):
        self.expect("if")
        guard = self.expr(False)
        yes = self.block()
        no = None
        if expression or self.kind == "else":
            self.expect("else")
            if self.kind == "if":
                with self.nested():
                    no = self.if_form(expression=expression)
            else:
                no = self.block()
        return node("IfExpr" if expression else "IfStmt", guard, yes, no)

    @staticmethod
    def as_if_expr(branch):
        if branch is None or branch.kind != "IfStmt":
            return branch
        guard, yes, no = branch.parts
        no = Parser.as_if_expr(no)
        return node("IfExpr", guard, yes, no) if no is not None else None


    def match_expr(self):
        self.expect("match")
        subject = self.expr(False)
        self.expect("{")
        arms = []
        while self.kind in PAT_START:
            pat = self.pattern()
            guard = self.expr(False) if self.accept("if") else None
            self.expect("=>")
            if self.kind == "{":
                arms.append(node("Arm", pat, guard, self.block()))
                self.accept(",")
            else:
                body = self.jump() if self.kind in JUMPS else self.expr()
                arms.append(node("Arm", pat, guard, body))
                if not self.accept(","):
                    break
        self.expect("}")
        return node("Match", subject, tuple(arms))

    def quant_or_reduce(self):
        head = self.take()
        self.expect("(")
        name = self.ident()
        self.expect("in")
        range_ = self.range()
        self.expect(":")
        body = self.expr()
        self.expect(")")
        return node("Reduce" if head.kind in REDUCERS else "Quant", head, name, range_, body)

    def range(self):
        start = self.expr()
        op = self.take() if self.kind == "..=" else self.expect("..")
        return node("Range", start, op, self.expr())

    def pattern(self):
        first = self.pat_atom()
        if self.kind != "|":
            return first
        parts = [first]
        while self.accept("|"):
            parts.append(self.pat_atom())
        return Node("OrPat", tuple(parts))

    def pat_atom(self):
        if self.accept("_"):
            return node("WildcardPat")
        if self.kind in LIT_PAT:
            low = self.lit_pat()
            return node("RangePat", low, self.lit_pat()) if self.accept("..=") else low
        if self.accept("."):
            name = self.ident()
            return node("TagPat", name, self.pat_payload())
        path = self.path()
        if self.accept("{"):
            fields = self.list_of(self.field_pat, {"Ident"}, optional=True)
            self.expect("}")
            return node("StructPat", path, fields)
        payload = self.pat_payload()
        return node("PayloadPat", path, payload) if payload is not None else node("PathPat", path)

    def lit_pat(self):
        if minus := self.accept("-"):
            return node("LitPat", minus, self.expect("IntLit"))
        if self.kind not in LIT_PAT:
            self.error("expected a non-float literal pattern")
        return node("LitPat", self.take())

    def pat_payload(self):
        if self.accept("("):
            payload = self.pattern()
            self.expect(")")
            return payload
        return None

    def field_pat(self):
        name = self.ident()
        return node("FieldPat", name, self.pattern() if self.accept(":") else None)

    def block(self):
        self.expect("{")
        stmts = self.stmts("}")
        self.expect("}")
        return stmts

    def stmts(self, end, parts=None):
        if parts is None:
            parts = []
        while self.kind != end:
            if self.kind in STMT_START:
                parts.append(self.non_expr_stmt())
                continue
            # This is Expr<f>⁻: leading if and match were dispatched above.
            start, left = self.token, self.expr()
            if self.finish_expr_stmt(start, left, end, parts):
                break
        return Node("Block", tuple(parts))

    def finish_expr_stmt(self, start, left, end, parts):
        if self.kind in ASSIGN:
            if not is_place(left):
                self.error("W1: assignment requires a place on its left", token=start)
            op = self.take()
            parts.append(node("Assign", left, op, self.expr()))
            self.expect(";")
        elif self.accept(";"):
            parts.append(node("ExprStmt", left))
        else:
            if self.kind != end:
                self.error(f"expected ';' or {end!r} after expression")
            parts.append(node("Tail", left))
            return True
        return False

    def non_expr_stmt(self):
        kind = self.kind
        if kind in {"let", "var"}:
            return self.binding()
        if ghost := self.accept("ghost"):
            return node("Ghost", ghost, self.binding())
        if kind == "if":
            return self.if_form(expression=False)
        if kind == "match":
            return self.match_expr()
        if kind == "{":
            return self.block()
        if kind in {"while", "for"}:
            return self.loop()
        if kind == "with":
            self.take()
            bindings = self.list_of(self.with_bind, RETURN_MODES | {"Ident"})
            return node("With", bindings, self.block())
        if kind == "scope":
            return self.scope()
        return self.kw_stmt()

    def binding(self):
        kind = self.take().kind if self.kind == "let" else self.expect("var").kind
        pat = self.pattern() if kind == "let" else self.ident()
        typ = self.type() if self.accept(":") else None
        self.expect("=")
        value = self.expr()
        otherwise = self.block() if kind == "let" and self.accept("else") else None
        self.expect(";")
        return node(kind, pat, typ, value, otherwise)

    def loop(self):
        head = self.take()
        pat = None
        is_for = head.kind == "for"
        if is_for:
            start = self.token
            pat = self.pattern()
            if pat.kind != "PathPat" or len(pat.parts[0].parts) != 1:
                self.error("W1: a for pattern must be a single identifier", token=start)
            self.expect("in")
        value = self.expr(False)
        if is_for and self.kind in {"..", "..="}:
            value = node("Range", value, self.take(), self.expr(False))
        clauses, last = [], -1
        order = {"invariant": 0, "decreases": 1, "bound": 2}
        while self.kind in order:
            token = self.take()
            rank = order[token.kind]
            if is_for and rank != 0:
                self.error("W2: for admits only invariant clauses", token=token)
            if rank < last or rank == last > 0:
                self.error("W2: loop clauses are out of order or repeated", token=token)
            last = rank
            with self.context("clause", "loop " + token.kind):
                clauses.append(node(token.kind, self.expr(False)))
        with self.context("loop_depth", self.loop_depth + 1):
            return node(head.kind, pat, value, tuple(clauses), self.block())

    def with_bind(self):
        mode = self.take() if self.kind in RETURN_MODES else None
        name = self.ident()
        self.expect("=")
        return node("WithBind", mode, name, self.expr(False))

    def scope(self):
        self.expect("scope")
        self.expect("cap")
        cap = self.ident()
        self.expect("{")
        spawns = [self.spawn()]
        while self.kind == "spawn":
            if len(spawns) == 64:
                self.error("a scope allows at most 64 spawns")
            spawns.append(self.spawn())
        self.expect("}")
        self.expect("join")
        return node("Scope", cap, tuple(spawns), self.block())

    def spawn(self):
        self.expect("spawn")
        name = self.ident()
        self.expect("=")
        fn = self.path()
        args = self.args()
        self.expect(";")
        return node("Spawn", name, fn, args)

    def jump(self):
        jump = self.take()
        value = None
        if jump.kind == "fail" or jump.kind == "return" and self.kind in EXPR_START:
            value = self.expr()
        elif jump.kind in {"break", "continue"} and (not self.loop_depth or self.defer_depth):
            self.error(f"W4: {jump.kind} requires a loop and is forbidden in defer", token=jump)
        return node("Jump", jump, value)

    def kw_stmt(self):
        if self.kind in JUMPS:
            stmt = self.jump()
        elif self.accept("assert"):
            with self.context("assert_depth", self.assert_depth + 1):
                stmt = node("Assert", self.expr())
        else:
            op = self.take()  # defer or errdefer, selected by STMT_START.
            with self.context("defer_depth", self.defer_depth + 1):
                if self.kind == "{":
                    return node(op.kind, self.block())
                stmt = node(op.kind, self.expr())
        self.expect(";")
        return stmt


def is_path(value):
    while value.kind == "Field":
        value = value.parts[0]
    return value.kind == "Name"


def is_place(value):
    # Resolution determines that a root is mutable and a bracket really indexes.
    while value.kind in {"Group", "Field", "Bracket"}:
        if value.kind == "Bracket":
            args = value.parts[1]
            if len(args) != 1 or args[0].kind in {"OpenRange", "Range"}:
                return False
        value = value.parts[0]
    return value.kind == "Name"


def free_roots(tree):
    """Syntactic root mentions outside old(...), for the default failure frame."""
    stack = [tree]
    while stack:
        item = stack.pop()
        if isinstance(item, tuple):
            stack.extend(item)
        elif isinstance(item, Node):
            if item.kind == "Name":
                yield item.parts[0].text
            elif (item.kind != "Call" or item.parts[0].kind != "Name"
                  or item.parts[0].parts[0].text != "old"):
                stack.extend(item.parts)


def parse(source, *, fragment=False, first_line=1, std=False):
    # A delimited expression adds several Python frames per grammar level.
    # The parser enforces P090 before the host recursion limit is reached.
    limit = sys.getrecursionlimit()
    sys.setrecursionlimit(max(limit, 4096))
    try:
        parser = Parser(Lexer(source, first_line).tokens(), std=std)
        return parser.fragment() if fragment else parser.file()
    finally:
        sys.setrecursionlimit(limit)


DEFAULT_INPUT = Path(__file__).resolve().parents[1] / "specs"
SHOWCASE_DOC = "02-memory-verify-effects-compiler-showcases.md"
SHOWCASE_HEADING = re.compile(r"^### §9([abc])(?:\s|$)")
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})[ \t]*(.*)$")


@dataclass(frozen=True)
class Snippet:
    first_line: int
    source: str
    fragment: bool
    showcase: str = ""


def snippets(path):
    """Read explicit bl fences and the three legacy, unlabelled §9 fixtures."""
    fence, heading, selected = None, "", None
    canonical = path.name == SHOWCASE_DOC
    for line_no, line in enumerate(path.read_text(encoding="utf-8").split("\n"), 1):
        match = FENCE.fullmatch(line)
        if fence is not None:
            if match and match[1][0] == fence[0] and len(match[1]) >= len(fence) and not match[2].strip():
                if selected is not None:
                    start, fragment, showcase = selected
                    yield Snippet(start, "\n".join(lines) + "\n", fragment, showcase)
                fence, selected = None, None
            elif selected is not None:
                lines.append(line)
            continue
        if canonical and line.startswith("#"):
            section = SHOWCASE_HEADING.match(line)
            heading = section[1] if section else ""
        if match:
            fence, info = match[1], match[2].split()
            explicit = fence[0] == "`" and info[:1] == ["bl"]
            legacy = fence[0] == "`" and heading and not info
            if (explicit or legacy) and not {"ignore", "invalid"}.intersection(info[1:]):
                selected = line_no + 1, not heading and "fragment" in info[1:], heading
                lines = []
                heading = ""
    if selected is not None:
        raise ValueError(f"line {selected[0] - 1}: unterminated BiggerLang fence")


def location(source, offset, first_line):
    return first_line + source.count("\n", 0, offset), offset - source.rfind("\n", 0, offset)


def run_mutants(path, snippet):
    # Pin the edit and expected diagnostic location: an unrelated failure isn't a pass.
    quant = "ensures forall(k in 0..out.count: out.items[k].body.hi <= src.len)"
    fail = "fail .TooMany;\n        }"
    mutants = (
        ("M07", "@wrap_add(acc, src[i])", "acc +% src[i]", "L010", len("acc "), "+%"),
        ("M20", quant, quant.replace("forall(", "forall ")[:-1],
         "P001", len("ensures forall "), "expected '('"),
        ("M21", fail, fail.replace(";", ""), "P001", len(fail) - 2, "expected ';'"),
    )
    passed = 0
    for name, old, new, code, offset, message in mutants:
        if snippet.source.count(old) != 1:
            print(f"{path}: {name}: edit target must occur once in §9c", file=sys.stderr)
            continue
        edit = snippet.source.index(old)
        mutated = snippet.source[:edit] + new + snippet.source[edit + len(old):]
        line, column = location(mutated, edit + offset, snippet.first_line)
        try:
            parse(mutated, first_line=snippet.first_line)
        except Diagnostic as exc:
            token = exc.token
            if (exc.code, token.line, token.column) == (code, line, column) and message in str(exc):
                print(f"{path}:{line}:{column}: {name} rejected with {code} ({exc})")
                passed += 1
            else:
                show_error(path, exc, prefix=f"{name}: expected {code} at {line}:{column}; got ")
        else:
            print(f"{path}:{line}:{column}: {name}: unexpectedly parsed; expected {code}", file=sys.stderr)
    return passed


def show_error(path, exc, prefix=""):
    token = exc.token
    print(f"{path}:{token.line}:{token.column}: {prefix}{exc.code}: {exc}", file=sys.stderr)


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--mutants", action="store_true", help="check the three lexical/syntax mutants of §9c")
    cli.add_argument("paths", metavar="file_or_dir", type=Path, nargs="*")
    args = cli.parse_args(argv)
    paths, seen, failed = [], set(), False
    for path in args.paths or [DEFAULT_INPUT]:
        if path.is_dir():
            paths.extend(sorted(p for p in path.rglob("*") if p.is_file() and p.suffix.lower() == ".md"))
        elif path.is_file():
            paths.append(path)
        else:
            print(f"{path}: input not found", file=sys.stderr)
            failed = True
    count = passed = mutant_passed = 0
    frame_parser = []
    for path in paths:
        key = path.resolve()
        if key in seen:
            continue
        seen.add(key)
        showcases = set()
        try:
            for snippet in snippets(path):
                count += 1
                if snippet.showcase:
                    showcases.add(snippet.showcase)
                if snippet.showcase == "c":
                    frame_parser.append((path, snippet))
                try:
                    parse(snippet.source, fragment=snippet.fragment, first_line=snippet.first_line)
                    passed += 1
                except Diagnostic as exc:
                    show_error(path, exc)
        except (OSError, ValueError) as exc:
            print(f"{path}: {exc}", file=sys.stderr)
            failed = True
        if path.name == SHOWCASE_DOC and (missing := sorted({"a", "b", "c"} - showcases)):
            names = ", ".join("§9" + s for s in missing)
            print(f"{path}: missing showcase fence(s): {names}", file=sys.stderr)
            failed = True
    print(f"Parsed {passed}/{count} BiggerLang blocks.", flush=True)
    if args.mutants:
        if not frame_parser and not any(path.name == SHOWCASE_DOC for path in paths):
            canonical_doc = DEFAULT_INPUT / "constitution" / SHOWCASE_DOC
            try:
                frame_parser.extend((canonical_doc, s) for s in snippets(canonical_doc) if s.showcase == "c")
            except (OSError, ValueError) as exc:
                print(f"{canonical_doc}: {exc}", file=sys.stderr)
                failed = True
        if len(frame_parser) != 1:
            print("--mutants requires exactly one §9c Showcase input", file=sys.stderr)
            failed = True
        else:
            mutant_passed = run_mutants(*frame_parser[0])
        print(f"Rejected {mutant_passed}/3 mutants with their expected diagnostic.")
    return int(failed or passed != count or args.mutants and mutant_passed != 3)


if __name__ == "__main__":
    sys.exit(main())