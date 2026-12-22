/// Brace-aware token stream for classic OGRE scripts (`.material`, `.particle`, `.compositor`).
///
/// Supports `//` line comments, quoted identifiers, arbitrary multi-line formatting, and compact
/// single-line `{ ... }` blocks without fragile line-splitting assumptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OgreTokenKind {
    Word(String),
    OpenBrace,
    CloseBrace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OgreToken {
    pub kind: OgreTokenKind,
    pub line: usize,
}

/// Tokenizes an OGRE script source into a flat stream of words and `{` / `}` delimiters.
pub fn tokenize_ogre_script(source: &str) -> Vec<OgreToken> {
    let mut tokens = Vec::new();
    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_line_comment(raw_line);
        let mut chars = line.chars().peekable();
        while let Some(&ch) = chars.peek() {
            if ch.is_whitespace() {
                chars.next();
                continue;
            }
            if ch == '{' {
                chars.next();
                tokens.push(OgreToken {
                    kind: OgreTokenKind::OpenBrace,
                    line: line_no,
                });
                continue;
            }
            if ch == '}' {
                chars.next();
                tokens.push(OgreToken {
                    kind: OgreTokenKind::CloseBrace,
                    line: line_no,
                });
                continue;
            }
            if ch == '"' {
                chars.next();
                let mut quoted = String::new();
                for next in chars.by_ref() {
                    if next == '"' {
                        break;
                    }
                    quoted.push(next);
                }
                tokens.push(OgreToken {
                    kind: OgreTokenKind::Word(quoted),
                    line: line_no,
                });
                continue;
            }
            let mut word = String::new();
            while let Some(&next) = chars.peek() {
                if next.is_whitespace() || next == '{' || next == '}' || next == '"' {
                    break;
                }
                word.push(next);
                chars.next();
            }
            if !word.is_empty() {
                tokens.push(OgreToken {
                    kind: OgreTokenKind::Word(word),
                    line: line_no,
                });
            }
        }
    }
    tokens
}

fn strip_line_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    let mut in_quotes = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_quotes = !in_quotes;
        } else if !in_quotes && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            return &raw[..i];
        }
        i += 1;
    }
    raw
}

/// Cursor helper over tokenized OGRE scripts.
pub struct OgreTokenCursor<'a> {
    tokens: &'a [OgreToken],
    pos: usize,
}

impl<'a> OgreTokenCursor<'a> {
    pub fn new(tokens: &'a [OgreToken]) -> Self {
        Self { tokens, pos: 0 }
    }

    pub fn peek(&self) -> Option<&'a OgreToken> {
        self.tokens.get(self.pos)
    }

    pub fn next_token(&mut self) -> Option<&'a OgreToken> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    pub fn next_word(&mut self) -> Option<(&'a str, usize)> {
        if let Some(OgreToken {
            kind: OgreTokenKind::Word(w),
            line,
        }) = self.tokens.get(self.pos)
        {
            self.pos += 1;
            Some((w.as_str(), *line))
        } else {
            None
        }
    }

    /// Consumes up to `max_count` consecutive float words without advancing past keywords or braces.
    pub fn take_f32s(&mut self, max_count: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(max_count);
        while out.len() < max_count {
            let Some(OgreToken {
                kind: OgreTokenKind::Word(w),
                ..
            }) = self.tokens.get(self.pos)
            else {
                break;
            };
            if let Ok(val) = w.parse::<f32>() {
                out.push(val);
                self.pos += 1;
            } else {
                break;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_single_line_and_comments_cleanly() {
        let src = r#"
            // leading comment
            particle_system "Sparks/01" { quota 32 emitter Point { emission_rate 40 } } // trailing
        "#;
        let toks = tokenize_ogre_script(src);
        let words: Vec<&str> = toks
            .iter()
            .map(|t| match &t.kind {
                OgreTokenKind::Word(w) => w.as_str(),
                OgreTokenKind::OpenBrace => "{",
                OgreTokenKind::CloseBrace => "}",
            })
            .collect();
        assert_eq!(
            words,
            vec![
                "particle_system",
                "Sparks/01",
                "{",
                "quota",
                "32",
                "emitter",
                "Point",
                "{",
                "emission_rate",
                "40",
                "}",
                "}"
            ]
        );
    }
}
