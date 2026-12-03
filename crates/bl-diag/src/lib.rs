use std::collections::BTreeMap;
use std::fmt;

/// Source file identifier within a compilation session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FileId(pub u32);

/// Byte-offset span in a UTF-8 source buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Span {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub const DUMMY: Span = Span {
        file: FileId(0),
        start: 0,
        end: 0,
    };

    #[inline]
    pub const fn new(file: FileId, start: u32, end: u32) -> Self {
        Self { file, start, end }
    }

    #[inline]
    pub const fn merge(self, other: Span) -> Span {
        let start = if self.start < other.start {
            self.start
        } else {
            other.start
        };
        let end = if self.end > other.end {
            self.end
        } else {
            other.end
        };
        Span {
            file: self.file,
            start,
            end,
        }
    }
}

/// 1-indexed line and column computed from a byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineCol {
    pub line: u32,
    pub col: u32,
}

/// Fast line-start table for O(log L) byte-offset to line/column lookup.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub id: FileId,
    pub name: String,
    pub source: String,
    line_starts: Vec<u32>,
}

impl SourceFile {
    pub fn new(id: FileId, name: impl Into<String>, source: impl Into<String>) -> Self {
        let source = source.into();
        let mut line_starts = vec![0u32];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push((idx + 1) as u32);
            }
        }
        Self {
            id,
            name: name.into(),
            source,
            line_starts,
        }
    }

    pub fn line_col(&self, offset: u32) -> LineCol {
        let clamped = offset.min(self.source.len() as u32);
        let idx = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[idx];
        LineCol {
            line: (idx + 1) as u32,
            col: (clamped - line_start) + 1,
        }
    }

    pub fn line_text(&self, line_1based: u32) -> &str {
        if line_1based == 0 {
            return "";
        }
        let idx = (line_1based - 1) as usize;
        if idx >= self.line_starts.len() {
            return "";
        }
        let start = self.line_starts[idx] as usize;
        let end = if idx + 1 < self.line_starts.len() {
            (self.line_starts[idx + 1] as usize).saturating_sub(1)
        } else {
            self.source.len()
        };
        self.source
            .get(start..end)
            .unwrap_or("")
            .trim_end_matches('\r')
    }

    pub fn slice(&self, span: Span) -> &str {
        let s = (span.start as usize).min(self.source.len());
        let e = (span.end as usize).min(self.source.len());
        if s <= e {
            &self.source[s..e]
        } else {
            ""
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self { files: Vec::new() }
    }

    pub fn add_file(&mut self, name: impl Into<String>, source: impl Into<String>) -> FileId {
        let id = FileId(self.files.len() as u32);
        self.files.push(SourceFile::new(id, name, source));
        id
    }

    pub fn get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id.0 as usize)
    }

    pub fn files(&self) -> &[SourceFile] {
        &self.files
    }
}

/// Machine-applicable repair hint (§6.7, at most 2 per diagnostic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixHint {
    pub op: String,
    pub text: String,
    pub span: Option<Span>,
}

impl FixHint {
    pub fn new(op: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            op: op.into(),
            text: text.into(),
            span: None,
        }
    }

    pub fn with_span(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }
}

/// Sparse counterexample value for §6.7 JSON output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CexVal {
    Scalar(String),
    Pair { old: String, now: String },
    SparseMap(BTreeMap<String, CexVal>),
}

impl CexVal {
    pub fn to_json(&self) -> String {
        match self {
            CexVal::Scalar(s) => json_str(s),
            CexVal::Pair { old, now } => {
                format!("{{\"old\":{},\"now\":{}}}", json_str(old), json_str(now))
            }
            CexVal::SparseMap(m) => {
                let mut out = String::from("{");
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&json_str(k));
                    out.push(':');
                    out.push_str(&v.to_json());
                }
                out.push('}');
                out
            }
        }
    }
}

/// Structured diagnostic across all phases (L/P/R/T/C/O/K/G/V/S/F).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    pub span: Span,
    pub fn_name: Option<String>,
    pub goal: Option<String>,
    pub why: Option<String>,
    pub path_lines: Vec<u32>,
    pub cex: BTreeMap<String, CexVal>,
    pub fixes: Vec<FixHint>,
}

impl Diagnostic {
    pub fn new(code: impl Into<String>, span: Span, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            span,
            fn_name: None,
            goal: None,
            why: None,
            path_lines: Vec::new(),
            cex: BTreeMap::new(),
            fixes: Vec::new(),
        }
    }

    pub fn with_fn(mut self, name: impl Into<String>) -> Self {
        self.fn_name = Some(name.into());
        self
    }

    pub fn with_goal(mut self, goal: impl Into<String>, why: impl Into<String>) -> Self {
        self.goal = Some(goal.into());
        self.why = Some(why.into());
        self
    }

    pub fn with_path(mut self, lines: Vec<u32>) -> Self {
        self.path_lines = lines;
        self
    }

    pub fn with_cex(mut self, key: impl Into<String>, val: CexVal) -> Self {
        self.cex.insert(key.into(), val);
        self
    }

    pub fn with_fix(mut self, fix: FixHint) -> Self {
        if self.fixes.len() < 2 {
            self.fixes.push(fix);
        }
        self
    }

    /// Format compact human-readable diagnostic line with source context.
    pub fn render(&self, sm: &SourceMap) -> String {
        let mut out = String::new();
        if let Some(sf) = sm.get(self.span.file) {
            let lc = sf.line_col(self.span.start);
            out.push_str(&format!(
                "{}:{}:{}: [{}] {}",
                sf.name, lc.line, lc.col, self.code, self.message
            ));
            let line_txt = sf.line_text(lc.line);
            if !line_txt.is_empty() {
                out.push_str(&format!("\n  {:>4} | {}", lc.line, line_txt));
            }
        } else {
            out.push_str(&format!("[{}] {}", self.code, self.message));
        }
        if let Some(g) = &self.goal {
            out.push_str(&format!("\n  goal: {}", g));
        }
        if let Some(w) = &self.why {
            out.push_str(&format!(" ({})", w));
        }
        if !self.cex.is_empty() {
            out.push_str("\n  cex: {");
            for (i, (k, v)) in self.cex.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format!("{}: {}", k, v.to_json()));
            }
            out.push('}');
        }
        for fix in &self.fixes {
            out.push_str(&format!("\n  fix ({}): {}", fix.op, fix.text));
        }
        out
    }

    /// Render compact §6.7 agent-actionable JSON diagnostic.
    pub fn to_json(&self, sm: &SourceMap) -> String {
        let (file_name, line) = if let Some(sf) = sm.get(self.span.file) {
            (sf.name.as_str(), sf.line_col(self.span.start).line)
        } else {
            ("<unknown>", 1)
        };
        let mut s = String::new();
        s.push_str("{\"v\":1,\"code\":");
        s.push_str(&json_str(&self.code));
        if let Some(fn_name) = &self.fn_name {
            s.push_str(",\"fn\":");
            s.push_str(&json_str(fn_name));
        }
        s.push_str(&format!(
            ",\"at\":{{\"f\":{},\"l\":{},\"b\":[{},{}]}}",
            json_str(file_name),
            line,
            self.span.start,
            self.span.end
        ));
        s.push_str(",\"msg\":");
        s.push_str(&json_str(&self.message));
        if let Some(goal) = &self.goal {
            s.push_str(",\"goal\":");
            s.push_str(&json_str(goal));
        }
        if let Some(why) = &self.why {
            s.push_str(",\"why\":");
            s.push_str(&json_str(why));
        }
        if !self.path_lines.is_empty() {
            s.push_str(",\"path\":[");
            for (i, l) in self.path_lines.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&l.to_string());
            }
            s.push(']');
        }
        if !self.cex.is_empty() {
            s.push_str(",\"cex\":");
            s.push_str(&CexVal::SparseMap(self.cex.clone()).to_json());
        }
        if !self.fixes.is_empty() {
            s.push_str(",\"fix\":[");
            for (i, fix) in self.fixes.iter().take(2).enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&format!(
                    "{{\"op\":{},\"text\":{}}}",
                    json_str(&fix.op),
                    json_str(&fix.text)
                ));
            }
            s.push(']');
        }
        s.push('}');
        s
    }
}

/// Collection of diagnostics sorted deterministically in source order (§9d).
#[derive(Debug, Clone, Default)]
pub struct DiagBag {
    diags: Vec<Diagnostic>,
}

impl DiagBag {
    pub fn new() -> Self {
        Self { diags: Vec::new() }
    }

    pub fn push(&mut self, diag: Diagnostic) {
        self.diags.push(diag);
    }

    pub fn extend(&mut self, other: DiagBag) {
        self.diags.extend(other.diags);
    }

    pub fn is_empty(&self) -> bool {
        self.diags.is_empty()
    }

    pub fn len(&self) -> usize {
        self.diags.len()
    }

    /// Deterministically sort diagnostics by (file, start, end, code).
    pub fn sort_deterministic(&mut self) {
        self.diags.sort_by(|a, b| {
            a.span
                .file
                .cmp(&b.span.file)
                .then(a.span.start.cmp(&b.span.start))
                .then(a.span.end.cmp(&b.span.end))
                .then(a.code.cmp(&b.code))
        });
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Diagnostic> {
        self.diags.iter()
    }

    pub fn into_vec(mut self) -> Vec<Diagnostic> {
        self.sort_deterministic();
        self.diags
    }

    pub fn first(&self) -> Option<&Diagnostic> {
        self.diags.first()
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

/// Escape a string as a JSON literal.
pub fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Format an integer symbolically if near standard machine boundaries (§6.7).
pub fn format_symbolic_int(val: i128, sym_bounds: &[(&str, i128)]) -> String {
    for &(name, b) in sym_bounds {
        if val == b {
            return name.to_string();
        }
        if val == b - 1 && b > 2 {
            return format!("{}-1", name);
        }
        if val == b + 1 && b > 2 {
            return format!("{}+1", name);
        }
    }
    if val == u64::MAX as i128 {
        return "2^64-1".to_string();
    }
    if val == u32::MAX as i128 {
        return "2^32-1".to_string();
    }
    val.to_string()
}
