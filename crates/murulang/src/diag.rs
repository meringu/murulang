//! Errors and warnings, with the place in the source they are about.

/// A byte range in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }

    pub fn to(self, other: Span) -> Span {
        Span::new(self.start, other.end.max(self.start))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub span: Span,
    pub message: String,
    /// What to do about it, when that is known.
    pub help: Option<String>,
    pub warning: bool,
}

impl Diag {
    pub fn error(span: Span, message: impl Into<String>) -> Self {
        Diag { span, message: message.into(), help: None, warning: false }
    }

    pub fn warning(span: Span, message: impl Into<String>) -> Self {
        Diag { warning: true, ..Diag::error(span, message) }
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// The message with its source line, for a terminal.
    pub fn render(&self, file: &str, source: &str) -> String {
        let start = self.span.start.min(source.len());
        let line_start = source[..start].rfind('\n').map_or(0, |i| i + 1);
        let line = source[line_start..].lines().next().unwrap_or("");
        let number = source[..start].matches('\n').count() + 1;
        let column = source[line_start..start].chars().count();
        let end = self.span.end.clamp(start, line_start + line.len().max(start - line_start));
        let width = source[start..end].chars().count().max(1);
        let gutter = " ".repeat(number.to_string().len());
        let mut out = format!(
            "{}: {}\n{gutter}--> {file}:{number}:{}\n{gutter} |\n{number} | {line}\n{gutter} | {}{}",
            if self.warning { "warning" } else { "error" },
            self.message,
            column + 1,
            " ".repeat(column),
            "^".repeat(width),
        );
        if let Some(help) = &self.help {
            out.push_str(&format!("\n{gutter} = {help}"));
        }
        out
    }
}
