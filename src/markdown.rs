//! Message Markdown, in the subset Fluxer accepts. Tables show up
//! as plain text.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    pub spoiler: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// May contain line breaks.
    pub text: String,
    pub style: Style,
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    Heading(u8),
    Small,
    /// Indentation and marker.
    Item(usize, String),
}

#[derive(Debug, PartialEq)]
pub enum Block {
    Text { kind: Kind, quote: bool, spans: Vec<Span> },
    Code(String),
}

pub fn parse(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let Some(len) = rest[start + 3..].find("```").filter(|&n| n > 0) else { break };
        let (before, code) = (&rest[..start], &rest[start + 3..start + 3 + len]);
        if !before.is_empty() {
            lines(before.strip_suffix('\n').unwrap_or(before), &mut out);
        }
        // The first line may be just the language name.
        let code = match code.split_once('\n') {
            Some((lang, body)) if !body.trim().is_empty() && !lang.trim_end().contains(char::is_whitespace) => body,
            _ => code,
        };
        out.push(Block::Code(code.trim_end().replace('\t', "    ")));
        rest = &rest[start + len + 6..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    if !rest.is_empty() {
        lines(rest, &mut out);
    }
    out
}

/// Text without markup, for quotes and notifications. Does not reveal spoilers.
pub fn plain(text: &str) -> String {
    let blocks = parse(text).into_iter().map(|b| match b {
        Block::Code(code) => code,
        Block::Text { kind, spans, .. } => {
            let mut line = match kind {
                Kind::Item(_, marker) => format!("{marker} "),
                _ => String::new(),
            };
            let mut hidden = false;
            for s in spans {
                if !s.style.spoiler {
                    line.push_str(&s.text);
                } else if !hidden {
                    line.push_str("(spoiler)");
                }
                hidden = s.style.spoiler;
            }
            line
        }
    });
    blocks.collect::<Vec<_>>().join("\n")
}

fn lines(text: &str, out: &mut Vec<Block>) {
    // Consecutive plain lines form a single run: formatting may span across them.
    let mut pending: Option<(bool, String)> = None;
    let flush = |pending: &mut Option<(bool, String)>, out: &mut Vec<Block>| {
        if let Some((quote, text)) = pending.take() {
            out.push(Block::Text { kind: Kind::Text, quote, spans: spans(&text) });
        }
    };
    let mut quote_all = false;
    for line in text.lines() {
        let (quote, line) = if quote_all {
            (true, line)
        } else if let Some(l) = line.strip_prefix(">>> ") {
            quote_all = true;
            (true, l)
        } else if let Some(l) = line.strip_prefix("> ") {
            (true, l)
        } else {
            (line == ">", if line == ">" { "" } else { line })
        };
        let (kind, content) = classify(line);
        if kind == Kind::Text {
            match &mut pending {
                Some((q, text)) if *q == quote => {
                    text.push('\n');
                    text.push_str(content);
                }
                _ => {
                    flush(&mut pending, out);
                    pending = Some((quote, content.to_string()));
                }
            }
        } else {
            flush(&mut pending, out);
            out.push(Block::Text { kind, quote, spans: spans(content) });
        }
    }
    flush(&mut pending, out);
}

fn classify(line: &str) -> (Kind, &str) {
    let trimmed = line.trim_start_matches(' ');
    let indent = (line.len() - trimmed.len()) / 2;
    if let Some((mark, content)) = trimmed.split_once(' ').filter(|(_, c)| !c.trim().is_empty()) {
        let number = mark.strip_suffix('.').unwrap_or("");
        match mark {
            "#" | "##" | "###" if indent == 0 => return (Kind::Heading(mark.len() as u8), content.trim()),
            "-#" if indent == 0 => return (Kind::Small, content),
            "-" | "*" => return (Kind::Item(indent.min(5), "•".into()), content),
            _ if (1..=4).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit()) => {
                return (Kind::Item(indent.min(5), mark.into()), content)
            }
            _ => {}
        }
    }
    (Kind::Text, line)
}

fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    inline(text, Style::default(), 0, &mut out);
    out
}

fn push(out: &mut Vec<Span>, text: &str, style: Style, link: Option<&str>) {
    match out.last_mut() {
        Some(last) if last.style == style && link.is_none() && last.link.is_none() => last.text.push_str(text),
        _ => out.push(Span { text: text.into(), style, link: link.map(str::to_string) }),
    }
}

fn is_url(s: &str) -> bool {
    let host = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://"));
    host.is_some_and(|h| h.starts_with(char::is_alphanumeric) || h.starts_with('['))
}

fn inline(text: &str, style: Style, depth: usize, out: &mut Vec<Span>) {
    const MARKS: [&str; 7] = ["***", "**", "__", "~~", "||", "*", "_"];
    let mut i = 0;
    let mut before = ' ';
    while let Some(c) = text[i..].chars().next() {
        let rest = &text[i..];
        let mut used = 0;
        match c {
            '\\' => {
                if let Some(next) = rest[1..].chars().next().filter(char::is_ascii_punctuation) {
                    push(out, next.encode_utf8(&mut [0; 4]), style, None);
                    used = 2;
                }
            }
            '`' => {
                if let Some((n, end)) = code(rest) {
                    push(out, &rest[n..end], Style { code: true, ..style }, None);
                    used = end + n;
                }
            }
            '[' => {
                if let Some((label, url, len)) = masked(rest) {
                    push(out, label, style, Some(url));
                    used = len;
                }
            }
            '<' => {
                if let Some(end) = rest.find('>').filter(|&e| is_url(&rest[1..e]) && !rest[..e].contains(' ')) {
                    push(out, &rest[1..end], style, Some(&rest[1..end]));
                    used = end + 1;
                }
            }
            'h' if !before.is_alphanumeric() && is_url(rest) => {
                let url = bare_url(rest);
                push(out, url, style, Some(url));
                used = url.len();
            }
            '*' | '_' | '~' | '|' if depth < 8 => {
                for mark in MARKS.iter().filter(|m| rest.starts_with(**m)) {
                    let Some(end) = closing(rest, mark, before) else { continue };
                    let mut inner = style;
                    match *mark {
                        "***" => (inner.bold, inner.italic) = (true, true),
                        "**" => inner.bold = true,
                        "__" => inner.underline = true,
                        "~~" => inner.strike = true,
                        "||" => inner.spoiler = true,
                        _ => inner.italic = true,
                    }
                    inline(&rest[mark.len()..end], inner, depth + 1, out);
                    used = end + mark.len();
                    break;
                }
            }
            _ => {}
        }
        if used == 0 {
            used = c.len_utf8();
            push(out, &rest[..used], style, None);
        }
        before = rest[..used].chars().next_back().unwrap_or(' ');
        i += used;
    }
}

/// Fence length and position of the one closing the code at the start of `s`.
fn code(s: &str) -> Option<(usize, usize)> {
    let n = s.len() - s.trim_start_matches('`').len();
    let end = s[n..].find(&s[..n])? + n;
    (end > n).then_some((n, end))
}

/// `[text](address)`: text, address and total length.
fn masked(s: &str) -> Option<(&str, &str, usize)> {
    let middle = s.find("](")?;
    let label = &s[1..middle];
    let mut depth = 0;
    let end = s[middle + 2..].find(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth < 0
    })? + middle + 2;
    let url = s[middle + 2..end].trim_start_matches('<').trim_end_matches('>');
    let valid = is_url(url) && !url.contains(char::is_whitespace) && !label.trim().is_empty() && !label.contains(['\n', '[']);
    valid.then_some((label, url, end + 1))
}

/// Bare address in the text, without the punctuation that follows it.
fn bare_url(s: &str) -> &str {
    let mut url = &s[..s.find(|c: char| c.is_whitespace() || "<>\"".contains(c)).unwrap_or(s.len())];
    while let Some(last) = url.chars().next_back() {
        let open = last == ')' && url.matches('(').count() < url.matches(')').count();
        if !open && !".,;:!?'*~|".contains(last) {
            break;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
    url
}

/// Position of the marker closing the one opened at the start of `s`.
fn closing(s: &str, mark: &str, before: char) -> Option<usize> {
    let single = mark.len() == 1;
    let word = mark == "_";
    let opens = s[mark.len()..].chars().next()?;
    if single && (opens.is_whitespace() || s[1..].starts_with(mark)) || word && before.is_alphanumeric() {
        return None;
    }
    let mut j = mark.len();
    let mut last = ' ';
    while let Some(c) = s[j..].chars().next() {
        let at = &s[j..];
        if c == '\\' {
            j += 1 + at[1..].chars().next().map_or(0, char::len_utf8);
            last = 'x';
            continue;
        }
        if let Some((n, end)) = (c == '`').then(|| code(at)).flatten() {
            j += end + n;
            last = '`';
            continue;
        }
        if at.starts_with(mark) && j > mark.len() {
            let run = at.len() - at.trim_start_matches(c).len();
            if single && run == 2 {
                j += 2;
                last = c;
                continue;
            }
            // In "**a *b***", the last two close the bold.
            let end = if mark.len() == 2 && run == 3 { j + 1 } else { j };
            let next = s[end + mark.len()..].chars().next().unwrap_or(' ');
            if !(single && last.is_whitespace() || word && next.is_alphanumeric()) {
                return Some(end);
            }
        }
        last = c;
        j += c.len_utf8();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Summary of a text: each run with the letters of its styles.
    fn show(text: &str) -> String {
        let part = |s: &Span| {
            let t = s.style;
            let flags = [(t.bold, 'b'), (t.italic, 'i'), (t.underline, 'u'), (t.strike, 's'), (t.code, 'c'), (t.spoiler, 'h')];
            let mut f: String = flags.iter().filter(|f| f.0).map(|f| f.1).collect();
            if s.link.is_some() {
                f.push('l');
            }
            if f.is_empty() { s.text.clone() } else { format!("{f}[{}]", s.text) }
        };
        spans(text).iter().map(part).collect()
    }

    #[test]
    fn inline_styles() {
        for (text, expected) in [
            ("a **b** *c* _d_ __e__ ~~f~~ `g*h*` ||i||", "a b[b] i[c] i[d] u[e] s[f] c[g*h*] h[i]"),
            ("***x*** **a *b***", "bi[x] b[a ]bi[b]"),
            ("*a **b** c*", "i[a ]bi[b]i[ c]"),
            ("**duas\nlinhas**", "b[duas\nlinhas]"),
            ("nome_de_arquivo 3 * 4 * 5 ** \\*x\\*", "nome_de_arquivo 3 * 4 * 5 ** *x*"),
            ("**aberto e *só", "**aberto e *só"),
            ("veja https://a.com/x_y_z. **https://b.com**", "veja l[https://a.com/x_y_z]. bl[https://b.com]"),
            ("[site](https://a.com/(b)) [x](javascript:1)", "l[site] [x](javascript:1)"),
            ("ação 😀 **é**", "ação 😀 b[é]"),
            ("****", "****"),
            ("||", "||"),
        ] {
            assert_eq!(show(text), expected, "{text}");
        }
    }

    #[test]
    fn blocks() {
        let kinds = |text: &str| -> Vec<String> {
            let name = |b: &Block| match b {
                Block::Code(c) => format!("code:{c}"),
                Block::Text { kind, quote, spans } => format!("{kind:?}{}:{}", if *quote { ">" } else { "" }, spans[0].text),
            };
            parse(text).iter().map(name).collect()
        };
        assert_eq!(kinds("# T\na\nb\n- i\n  2. j\n> q\n-# s"), [
            "Heading(1):T", "Text:a\nb", "Item(0, \"•\"):i", "Item(1, \"2.\"):j", "Text>:q", "Small:s",
        ]);
        assert_eq!(kinds("x\n```rust\nlet a;\n```\ny"), ["Text:x", "code:let a;", "Text:y"]);
        assert_eq!(kinds("```um dois```"), ["code:um dois"]);
        assert_eq!(kinds("#canal\n-5 graus"), ["Text:#canal\n-5 graus"]);
    }

    #[test]
    fn plain_hides_spoilers() {
        assert_eq!(plain("**oi** ||segredo *total*||!"), "oi (spoiler)!");
    }
}
