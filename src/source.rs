pub mod diagnostics;
pub mod span;

pub struct SourceFile {
    pub name: String,
    pub text: String,
    line_starts: Vec<usize>,
    origins: Vec<Origin>,
}

pub struct Origin {
    pub line: usize,
    pub name: String,
    pub source_line: usize,
}

impl SourceFile {
    pub fn new(name: String, text: String) -> Self {
        let mut line_starts = vec![0];
        for (i, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(i + 1);
            }
        }
        SourceFile {
            name,
            text,
            line_starts,
            origins: Vec::new(),
        }
    }

    pub fn with_origins(name: String, text: String, origins: Vec<Origin>) -> Self {
        SourceFile {
            origins,
            ..SourceFile::new(name, text)
        }
    }

    pub fn location(&self, line: usize) -> (&str, usize) {
        let index = self.origins.partition_point(|origin| origin.line <= line);
        match self.origins[..index].last() {
            Some(origin) => (&origin.name, origin.source_line + line - origin.line),
            None => (&self.name, line),
        }
    }

    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let index = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let col = self.text[self.line_starts[index]..offset].chars().count() + 1;
        (index + 1, col)
    }

    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_starts[line - 1];
        let end = self
            .line_starts
            .get(line)
            .copied()
            .unwrap_or(self.text.len());
        self.text[start..end].trim_end_matches(|c| c == '\n' || c == '\r')
    }
}
