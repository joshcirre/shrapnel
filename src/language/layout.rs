//! Lower the indented `app` spelling into the existing grammar. This runs
//! after lexing, so quoted code, comments and ordinary identifiers are opaque.
//! All tokens keep a position in the original (possibly imported) source.
use super::{Location, Program, Token, hints, identifier_token};
use anyhow::{Context, Result, bail, ensure};

impl Program {
    // Keep compiler suggestions in the same syntax as the source file.
    pub(crate) fn wording(&self, classic: &'static str, indented: &'static str) -> &'static str {
        if self.uses_layout { indented } else { classic }
    }
}

fn at<'a>((line, _, column): Token, text: &'a str) -> Token<'a> {
    (line, text, column)
}

pub(super) fn expand<'a>(
    words: &[Token<'a>],
    end: Token<'a>,
    source: &[&str],
    locate: &impl Fn(usize, usize) -> Location,
    broken: bool,
) -> Result<Vec<Token<'a>>> {
    let app = words[0];
    let first = words.partition_point(|word| word.0 == app.0);
    if first != 2 || !identifier_token(words[1].1) {
        bail!(
            anyhow::anyhow!(unnamed(&words[1..first], source[app.0 - 1]))
                .context(locate(app.0, app.2))
        );
    }
    let mut layout = Layout {
        source,
        locate,
        broken,
        out: Vec::with_capacity(words.len() + 3),
    };
    layout.indentation(app)?;
    layout.out.extend([app, words[1], at(words[1], "{")]);
    layout.body(&words[first..], app.2, end, false)?;
    layout.out.push(at(end, "}"));
    Ok(layout.out)
}

/// What to say when the first line has something else than one word as a name.
fn unnamed(words: &[Token], line: &str) -> String {
    let named = |word: &Token| {
        let first = |c: char| c.is_alphanumeric() || matches!(c, '"' | '_' | '-' | '\'' | '&');
        word.1.starts_with(first)
    };
    let [first, ..] = words else {
        return "Give the app a name of one word, as in `app Tasks`".into();
    };
    if !words.iter().all(named) {
        return "Start with `app Name` on its own line".into();
    }
    let last = words[words.len() - 1];
    if let [name, title] = words
        && identifier_token(name.1)
        && title.1.starts_with('"')
    {
        return format!(
            "Leave out `{0}` here, so this is `app {1}`. What people read goes in `page {0}:`.",
            title.1, name.1
        );
    }
    let whole = line[first.2 - 1..last.2 - 1 + last.1.len()].replace('"', "");
    let part = |part: &str| {
        let part = part.trim_start_matches(|c: char| c.is_ascii_digit());
        let (first, rest) = part.split_at(part.len().min(1));
        first.to_ascii_uppercase() + rest
    };
    // Without its accents a word can become another one.
    let name: String = match whole.is_ascii() {
        true => whole
            .split(|c: char| !c.is_alphanumeric())
            .map(part)
            .collect(),
        false => String::new(),
    };
    let (kind, name) = match name.is_empty() {
        true => ("one word of plain letters", "Tasks"),
        false => ("one word", name.as_str()),
    };
    format!(
        "The name of an app is {kind}, as in `app {name}`. What people read goes in `page \"{whole}\":`."
    )
}

/// Whether a line that begins with this belongs to the one above it, if it
/// stands further in. No statement begins with one of these.
pub(super) fn follows(word: &str) -> bool {
    matches!(
        word,
        "+" | "*" | "/" | "%" | "??" | "and" | "or" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "->"
    )
}

/// Whether a line that ends in this goes on in the next one.
pub(super) fn goes_on(word: &str) -> bool {
    matches!(word, "+" | "-" | "*" | "/" | "%" | "+=" | "-=" | "??" | ",")
}

/// Whether the next declaration starts here, so that a comma before it was the
/// last one of a table or an enum.
fn declares(line: Token, rest: &[Token]) -> bool {
    let words = [
        "page",
        "table",
        "struct",
        "enum",
        "fn",
        "open",
        "pub",
        "component",
        "drill",
        "always",
        "signal",
        "wire",
        "layer",
    ];
    let [(_, word, column), (_, next, _), ..] = rest else {
        return false;
    };
    *column < line.2 && words.contains(word) && *next != "desc" && {
        identifier_token(next) || next.starts_with('"') || *next == "("
    }
}

struct Layout<'a, 's> {
    source: &'s [&'s str],
    locate: &'s dyn Fn(usize, usize) -> Location,
    /// Whether something is wrong for sure, so that a bracket without its other
    /// one shouldn't take the next statements along.
    broken: bool,
    out: Vec<Token<'a>>,
}

/// Whether a value ended with this word, and another statement begins with the
/// next one.
fn parts(first: Token, word: Token, next: Token) -> bool {
    let more = |word: &str| goes_on(word) || matches!(word, "and" | "or" | "not" | "raw");
    next.0 != word.0
        && next.2 <= first.2
        && !more(word.1)
        && !more(next.1)
        && !["(", "[", "{"].contains(&word.1)
        && (identifier_token(next.1) || next.1.starts_with('"'))
}

impl<'a> Layout<'a, '_> {
    fn indentation(&self, word: Token) -> Result<()> {
        if !self.source[word.0 - 1][..word.2 - 1]
            .bytes()
            .all(|b| b == b' ')
        {
            return Err(
                anyhow::anyhow!("Indent blocks with spaces").context((self.locate)(word.0, word.2))
            );
        }
        Ok(())
    }

    /// Whether the `:` at the end of this line is in a comment.
    fn hidden(&self, line: usize) -> bool {
        let text = line.checked_sub(1).map_or("", |at| self.source[at]);
        text.trim_end().ends_with(':')
    }

    // Parentheses, literal records and explicit braces may cover many lines.
    // Only a trailing colon outside those groups can open an indented block.
    fn line_len(&self, input: &[Token]) -> Result<usize> {
        let mut open = Vec::new();
        for (i, &token) in input.iter().enumerate() {
            match token.1 {
                "(" | "{" | "[" => open.push(token),
                ")" | "}" | "]" => {
                    let matching = matches!(
                        (open.pop().map(|w| w.1), token.1),
                        (Some("("), ")") | (Some("{"), "}") | (Some("["), "]")
                    );
                    if !matching {
                        return Err(anyhow::anyhow!("Unmatched `{}`", token.1)
                            .context((self.locate)(token.0, token.2)));
                    }
                }
                _ => {}
            }
            if self.broken
                && let Some(bracket) = open.last().filter(|bracket| bracket.1 != "{")
                && let Some(next) = input.get(i + 1)
                && parts(input[0], token, *next)
            {
                return Err(anyhow::anyhow!("Unclosed `{}`", bracket.1)
                    .context((self.locate)(bracket.0, bracket.2)));
            }
            if open.is_empty()
                && (!goes_on(token.1) || token.1 == "," && declares(input[0], &input[i + 1..]))
                && input.get(i + 1).is_none_or(|next| {
                    next.0 != token.0 && !(follows(next.1) && next.2 > input[0].2)
                })
            {
                return Ok(i + 1);
            }
        }
        if let Some(token) = open.pop() {
            let comment = self.source[token.0 - 1][token.2 - 1..].contains("//");
            let advice = match comment {
                true => ". Everything after `//` is a comment. To divide, write `/`.",
                false => "",
            };
            return Err(anyhow::anyhow!("Unclosed `{}`{advice}", token.1)
                .context((self.locate)(token.0, token.2)));
        }
        Ok(input.len())
    }

    fn body(
        &mut self,
        mut input: &[Token<'a>],
        base: usize,
        end: Token<'a>,
        module: bool,
    ) -> Result<()> {
        let mut columns = vec![base];
        let mut pending: Option<Token> = None;
        let mut contract = false;
        let mut above = end;
        let mut before = 0;
        while let Some(&first) = input.first() {
            let (line, rest) = input.split_at(self.line_len(input)?);
            input = rest;
            self.indentation(first)?;
            let here = || (self.locate)(first.0, first.2);
            if pending.take().is_some() {
                if first.2 <= *columns.last().unwrap() {
                    return Err(
                        anyhow::anyhow!("Expected an indented block after `:`").context(here())
                    );
                }
                columns.push(first.2);
            } else {
                while columns.len() > 1 && first.2 < *columns.last().unwrap() {
                    columns.pop();
                    self.out.push(at(first, "}"));
                }
                if first.2 != *columns.last().unwrap() {
                    let hidden = self.hidden(before);
                    return Err(anyhow::anyhow!("Unexpected indentation. {}", match hidden {
                        true => "The line above this ends in a comment, so its `:` doesn't count. To divide, write `/`.",
                        false => "Align with an enclosing block or end the previous line with `:`",
                    }).context(here()));
                }
            }
            before = line.last().map_or(0, |word| word.0);
            let top = columns.len() == 1;
            if top
                && !module
                && let [
                    (_, "module", _),
                    _,
                    (_, "{", _),
                    inner @ ..,
                    close @ (_, "}", _),
                ] = line
            {
                // Bundle inserts a wrapper around a sibling file. Its own
                // declarations start at the module's original indentation.
                self.out.extend_from_slice(&line[..3]);
                if let Some(start) = inner.first()
                    && inner
                        .windows(2)
                        .any(|pair| pair[0].1 == ":" && pair[1].0 != pair[0].0)
                {
                    self.body(inner, start.2, *close, true)?;
                } else {
                    // Preserve the original whitespace rules for brace-based modules.
                    self.out.extend_from_slice(inner);
                }
                self.out.push(*close);
                contract = false;
                continue;
            }

            // `open` marks the declaration that follows on the same line.
            let (line, first) = match line {
                [word @ (_, "open", _), rest @ ..] if top && !module && !rest.is_empty() => {
                    self.out.push(*word);
                    (rest, rest[0])
                }
                _ => (line, first),
            };

            // Contracts are checked before any body statements. Move the
            // virtual opening brace past the leading needs/fails clauses.
            if !top
                && matches!(first.1, "needs" | "fails")
                && line
                    .get(1)
                    .is_none_or(|w| identifier_token(w.1) || w.1 == "{")
            {
                if !contract || columns.len() != 2 {
                    // It can be right, under a word that begins no declaration.
                    if let Some(advice) = hints::undeclared(above.1).filter(|_| columns.len() == 2)
                    {
                        return Err(anyhow::anyhow!("Expected an app declaration.{advice}")
                            .context((self.locate)(above.0, above.2)));
                    }
                    return Err(anyhow::anyhow!(
                        "Place `{}` at the start of the declaration's body",
                        first.1
                    )
                    .context(here()));
                }
                let brace = self.out.pop().unwrap();
                self.out.extend_from_slice(line);
                self.out.push(brace);
                continue;
            }

            let last = *line.last().unwrap();
            let opens = last.1 == ":";
            let head = if opens { &line[..line.len() - 1] } else { line };
            if head.is_empty() {
                return Err(anyhow::anyhow!("Expected a block header before `:`").context(here()));
            }
            contract =
                top && opens && matches!(first.1, "pub" | "fn" | "page" | "component" | "screen");
            if top {
                above = first;
                self.declaration(head, opens).with_context(here)?;
            } else if let [name, left @ (_, "<", col), (_, "-", next), reply @ ..] = head
                && *next == col + 1
                && identifier_token(name.1)
            {
                self.out
                    .extend([at(*name, "let"), *name, at(*left, "="), at(*left, "await")]);
                self.out.extend_from_slice(reply);
            } else {
                self.out.extend_from_slice(head);
            }
            if opens {
                pending = Some(last);
                self.out.push(at(last, "{"));
            }
        }
        if let Some(colon) = pending {
            return Err(anyhow::anyhow!("Expected an indented block after `:`")
                .context((self.locate)(colon.0, colon.2)));
        }
        for _ in 1..columns.len() {
            self.out.push(at(end, "}"));
        }
        Ok(())
    }

    fn declaration(&mut self, line: &[Token<'a>], opens: bool) -> Result<()> {
        let first = line[0];
        match first.1 {
            "pub" => {
                let usage = "Use `pub(web) spark name(...):`, `pub(cli) spark name(...):`, `pub(cli) fn name(...) -> Text:`, `pub(agent) draft name(...):` or `pub(cli) fuse name(...):`";
                ensure!(
                    line.get(1).is_none_or(|word| word.1 != "fn"),
                    "Leave out `pub`. Everything below a `fn` can use it. Write `pub(cli) fn` if people should ask it in a terminal, or `pub(http) fn` for a device."
                );
                let close = line.iter().position(|w| w.1 == ")").context(usage)?;
                ensure!(opens && close > 2 && line[1].1 == "(", "{usage}");
                ensure!(
                    close % 2 == 1
                        && line[2..close].iter().enumerate().all(|(i, token)| {
                            if i % 2 == 0 {
                                identifier_token(token.1)
                            } else {
                                token.1 == ","
                            }
                        }),
                    "List public channels inside pub(...), separated by commas"
                );
                let mut rest = &line[close + 1..];
                // Everywhere but in front of `spark`, unless a parameter or the
                // action is called that.
                let odd = line.windows(2).enumerate().any(|(i, two)| {
                    let next = line.get(i + 2).map_or(":", |word| word.1);
                    let inside = i < close && i + 1 != close;
                    let after = two[0].1 == ")" && i != close && next == ":";
                    let before = ["spark", "draft", "fuse"].contains(&two[0].1);
                    two[1].1 == "final" && (inside || after || before && identifier_token(next))
                });
                if odd {
                    bail!(
                        "Write `final` in front of `spark`, as in `pub(web) final spark stop(id: Int):`"
                    );
                }
                let last = rest.first().filter(|word| word.1 == "final").copied();
                rest = &rest[usize::from(last.is_some())..];
                let op = *rest.first().context(usage)?;
                let kind = match op.1 {
                    "fuse" => "workflow",
                    "spark" => "action",
                    "draft" => "proposal",
                    "fn" => "fn",
                    _ => bail!("{usage}"),
                };
                self.out.push(at(first, "expose"));
                self.out.extend_from_slice(&line[2..close]);
                self.out.extend(last);
                self.out.push(at(op, kind));
                self.out.extend_from_slice(&rest[1..]);
            }
            "wire" => {
                ensure!(
                    !opens && line.len() >= 6 && line[2].1 == "." && line[4].1 == "=",
                    "Use `wire Signal.name = provider`"
                );
                self.out.extend([at(first, "provide"), at(first, "{")]);
                self.out.extend_from_slice(&line[1..4]);
                self.out.push(at(line[4], ":"));
                self.out.extend_from_slice(&line[5..]);
                self.out.push(at(*line.last().unwrap(), "}"));
            }
            "final" => {
                bail!(
                    "Write `final` in front of `spark`, as in `pub(web) final spark stop(id: Int):`"
                )
            }
            "spark" | "draft" | "fuse" => {
                let channel = match first.1 {
                    "spark" => "web",
                    "draft" => "agent",
                    _ => "cli",
                };
                bail!("Declare a channel first, e.g. `pub({channel}) {}`", first.1)
            }
            keyword => {
                let alias = match keyword {
                    "signal" => "effect",
                    "page" => "screen",
                    "drill" => "scenario",
                    _ => keyword,
                };
                self.out.push(at(first, alias));
                self.out.extend_from_slice(&line[1..]);
            }
        }
        Ok(())
    }
}
