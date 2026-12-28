use std::sync::LazyLock;

use regex::Regex;

/// A `GOTO: id` comment. Columns are UTF-16 code units, as LSP expects by default.
#[derive(Clone, Debug, PartialEq)]
pub struct Goto {
    pub id: String,
    pub order: Option<u32>,
    pub line: u32,
    pub tag_start: u32,
    pub tag_end: u32,
    /// Where the comment starts, or 0 when it is alone on its line.
    pub start: u32,
    /// Where deleting this goto starts: 0 when the comment is alone on its line, otherwise
    /// the end of the code before it.
    pub cut_start: u32,
    pub line_end: u32,
    pub last_line: bool,
}

// The tag must directly follow a comment delimiter, then an optional [N] order index, an
// optional colon, and the id (which may contain spaces): "// GOTO[1]: some id"
static GOTO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?://+|/\*+|\*+|#+|<!--|--+|;+|%+|<%--)[ \t]*(GOTO)\b(?:\[(\d+)\])?[ \t]*:?[ \t]*(.*?)\s*$",
    )
    .unwrap()
});

// Block-comment terminators that would otherwise end up in the id: {/* GOTO: foo */}
static TRAILING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*(?:\*+/\}?|--\}\}|-->|#\}|%\}|\}\})\s*$").unwrap());

pub fn utf16_len(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

pub fn parse(text: &str) -> Vec<Goto> {
    if !text.contains("GOTO") {
        return Vec::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = GOTO_RE.captures(line) else {
            continue;
        };
        let id = TRAILING_RE.replace(&m[3], "").trim().to_string();
        if id.is_empty() {
            continue;
        }
        let tag = m.get(1).unwrap();
        let prefix = &line[..m.get(0).unwrap().start()];
        // JSX comments sit inside braces: {/* GOTO: foo */}
        let alone = matches!(prefix.trim(), "" | "{");
        out.push(Goto {
            id,
            order: m.get(2).and_then(|n| n.as_str().parse().ok()),
            line: i as u32,
            tag_start: utf16_len(&line[..tag.start()]),
            tag_end: utf16_len(&line[..tag.end()]),
            start: if alone { 0 } else { utf16_len(prefix) },
            cut_start: if alone {
                0
            } else {
                utf16_len(prefix.trim_end())
            },
            line_end: utf16_len(line),
            last_line: i + 1 == lines.len() && !text.ends_with('\n'),
        });
    }
    out
}

/// If `before_cursor` ends in an unfinished goto id, the UTF-16 column the id starts at.
pub fn id_prefix_start(before_cursor: &str) -> Option<u32> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?://+|/\*+|\*+|#+|<!--|--+|;+|%+|<%--)[ \t]*GOTO\b(?:\[\d+\])?[ \t]*:?[ \t]*(.*)$",
        )
        .unwrap()
    });
    let m = RE.captures(before_cursor)?.get(1)?;
    Some(utf16_len(&before_cursor[..m.start()]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<(String, Option<u32>)> {
        parse(text).into_iter().map(|g| (g.id, g.order)).collect()
    }

    #[test]
    fn parses_delimiters_orders_and_spaces() {
        let text = "// GOTO: a\n# GOTO[2]: b c\n-- GOTO d\n<!-- GOTO: e -->\n{/* GOTO: f */}\n";
        assert_eq!(
            ids(text),
            vec![
                ("a".into(), None),
                ("b c".into(), Some(2)),
                ("d".into(), None),
                ("e".into(), None),
                ("f".into(), None),
            ]
        );
    }

    #[test]
    fn ignores_non_comments_and_lookalikes() {
        assert!(ids("let GOTO = 1;\n// GOTOS: x\n// GOTO:\n// goto: x\n").is_empty());
    }

    #[test]
    fn cut_range_keeps_code_before_trailing_comment() {
        let g = &parse("foo();  // GOTO: x")[0];
        assert_eq!(
            (g.cut_start, g.start, g.tag_start, g.line_end),
            (6, 8, 11, 18)
        );
        let g = &parse("    // GOTO: x\nnext")[0];
        assert_eq!((g.cut_start, g.last_line), (0, false));
        assert!(
            !parse("a\n// GOTO: x\n")[0].last_line,
            "a trailing newline is a line to join"
        );
        assert!(parse("a\n// GOTO: x")[0].last_line);
        assert!(parse("{/* GOTO: x */}")[0].cut_start == 0);
    }

    #[test]
    fn utf16_columns() {
        let g = &parse("é😀 // GOTO: x")[0];
        assert_eq!(g.tag_start, 7);
    }

    #[test]
    fn completion_prefix() {
        assert_eq!(id_prefix_start("// GOTO: ab"), Some(9));
        assert_eq!(id_prefix_start("  # GOTO[1] "), Some(12));
        assert_eq!(id_prefix_start("// TODO: ab"), None);
    }
}
