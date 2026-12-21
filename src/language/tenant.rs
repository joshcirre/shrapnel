//! A customer's version of an app. The file holds only what differs: new
//! bodies for functions the base declared `open`, and the customer's own
//! drills. Everything else comes from the base, so a new base release reaches
//! every customer and leaving the file behind returns to the standard app.
use super::{Bundle, Names, Program, SourceKind, bundle::ident};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Kept with a session, so an update can apply it to a newer base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tenant {
    pub name: String,
    pub source: String,
    /// The base this was last applied to, with its imports.
    pub base: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Function,
    Drill,
}

struct Section {
    part: Part,
    open: bool,
    name: String,
    lines: std::ops::Range<usize>,
}

/// A line without its comment, and its net depth of braces. Quoted text is
/// neither, as the lexer has it.
fn read(line: &str) -> (&str, isize) {
    let (mut quoted, mut escaped, mut depth) = (false, false, 0);
    for (at, byte) in line.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            _ if quoted => {}
            b'/' if line.as_bytes().get(at + 1) == Some(&b'/') => return (&line[..at], depth),
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
    }
    (line, depth)
}

fn code(line: &str) -> &str {
    read(line).0.trim()
}

/// What a section says. Indentation is kept, since it can carry meaning.
fn body(lines: &[&str], section: &Section) -> Vec<String> {
    lines[section.lines.clone()]
        .iter()
        .map(|line| read(line).0.trim_end())
        .map(|line| line.strip_prefix("open ").unwrap_or(line).to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// The inputs and result as written, up to the colon or brace.
fn signature(lines: &[&str], section: &Section) -> String {
    let text = body(lines, section).join(" ");
    let end = text.find([':', '{']).map_or(text.len(), |first| {
        // The colon after a parameter's name is not the end.
        let close = text.find(')').unwrap_or(first);
        text[close..]
            .find([':', '{'])
            .map_or(text.len(), |at| close + at)
    });
    text[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `tenant Northwind of refunds`
pub(super) fn header(source: &str) -> Option<&str> {
    let line = source.lines().map(code).find(|line| !line.is_empty())?;
    line.strip_prefix("tenant ")
}

pub(super) fn names(header: &str) -> Result<(&str, &str)> {
    header
        .split_once(" of ")
        .map(|(name, base)| (name.trim(), base.trim()))
        .filter(|(name, base)| ident(name) && ident(base) && name.len() <= 48)
        .context("Start a customer's file with `tenant Name of base`, where base.shr is beside it")
}

// A declaration starts at the first column. Its body, blank lines and
// comments run until the next one. An imported module is one declaration,
// whatever it contains.
fn heads(lines: &[&str]) -> Vec<usize> {
    let mut found = vec![];
    let mut inside = 0;
    for (n, line) in lines.iter().enumerate() {
        let (text, depth) = read(line);
        if inside > 0 {
            inside += depth;
            continue;
        }
        if text.starts_with(|c: char| !c.is_whitespace() && !")]}".contains(c)) {
            found.push(n);
            if text.starts_with("module ") {
                inside = depth.max(0);
            }
        }
    }
    found
}

fn sections(lines: &[&str]) -> Vec<Section> {
    let heads = heads(lines);
    let mut found = vec![];
    for (index, &start) in heads.iter().enumerate() {
        let head = lines[start];
        let (open, rest) = match head.strip_prefix("open ") {
            Some(rest) => (true, rest.trim_start()),
            None => (false, head),
        };
        let (part, name) = if let Some(rest) = rest.strip_prefix("fn ") {
            let name = rest.split('(').next().unwrap_or_default().trim();
            (Part::Function, name.to_owned())
        } else if let Some(rest) = rest.strip_prefix("drill ") {
            let text = rest.trim_start();
            let mut stream = serde_json::Deserializer::from_str(text).into_iter::<String>();
            let Some(Ok(title)) = stream.next() else {
                continue;
            };
            (Part::Drill, title)
        } else {
            continue;
        };
        let mut end = heads.get(index + 1).copied().unwrap_or(lines.len());
        while end > start + 1 && code(lines[end - 1]).is_empty() {
            end -= 1;
        }
        found.push(Section {
            part,
            open,
            name,
            lines: start..end,
        });
    }
    found
}

/// The program without the functions a customer replaced and the drills they
/// wrote. A customer's file that alters anything else changes this value.
fn shared(program: &Program, replaced: &Names, drills: &Names) -> Value {
    let mut value = json!(program);
    if let Some(functions) = value["functions"].as_object_mut() {
        functions.retain(|name, _| !replaced.contains(name));
    }
    // These are not part of what a program does, so it leaves them out.
    let scenarios = program.scenarios.keys();
    json!([
        value,
        program.examples.keys().collect::<Vec<_>>(),
        scenarios
            .filter(|name| !drills.contains(*name))
            .collect::<Vec<_>>(),
        program.browser.is_some(),
        program.open,
    ])
}

/// How a function can turn a decision away, itself or through another.
fn refuses(program: &Program, name: &str, seen: &mut Names) -> Option<String> {
    fn walk(program: &Program, code: &Value, seen: &mut Names) -> Option<String> {
        match code {
            Value::Array(items) => items.iter().find_map(|item| walk(program, item, seen)),
            Value::Object(map) => map.iter().find_map(|(key, inner)| {
                let called = inner[0].as_str().unwrap_or_default();
                match key.as_str() {
                    "Require" => return Some("uses `require`".into()),
                    // Nothing stops the other side from reaching zero.
                    "Binary" if inner[1] == "/" && !constant(&inner[2]) => {
                        return Some("divides by something that can be zero".into());
                    }
                    "Invoke" => {
                        if let Some(how) = refuses(program, called, seen) {
                            return Some(format!("calls {called}, which {how}"));
                        }
                    }
                    _ => {}
                }
                walk(program, inner, seen)
            }),
            _ => None,
        }
    }
    // A number written in the code, other than zero.
    fn constant(code: &Value) -> bool {
        let inner = code.get("Grouped").unwrap_or(code);
        inner["Value"].as_i64().is_some_and(|n| n != 0)
    }
    if !seen.insert(name.to_owned()) {
        return None;
    }
    let function = program.functions.get(name)?;
    walk(program, &json!(function.body), seen)
}

/// Everything after a drill's title, to run it under another name.
#[cfg(feature = "native")]
pub(crate) fn drill_body(source: &str, title: &str) -> Option<String> {
    let lines: Vec<_> = source.lines().collect();
    let mut all = sections(&lines).into_iter();
    let found = all.find(|s| s.part == Part::Drill && s.name == title)?;
    let (head, rest) = lines[found.lines].split_first()?;
    let text = &head[head.find('"')?..];
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<String>();
    stream.next()?.ok()?;
    let body = std::iter::once(&text[stream.byte_offset()..]).chain(rest.iter().copied());
    Some(body.collect::<Vec<_>>().join("\n") + "\n")
}

/// A line that goes on after the customer's declaration ends would swallow
/// the base app's next one, which then gets the blame.
fn unfinished(line: &str) -> bool {
    code(line).ends_with(['+', '-', '*', '/', '<', '>', '=', ',', '(', '[', '{', '.'])
}

impl Tenant {
    /// What this version replaces and adds, for a person to read.
    pub fn summary(&self) -> Value {
        let lines: Vec<_> = self.source.lines().collect();
        let base: Vec<_> = self.base.lines().collect();
        let known = sections(&base);
        let mut report = json!({"name":self.name,"replaces":[],"replaces_drills":[],"drills":[]});
        for section in sections(&lines) {
            let list = match section.part {
                Part::Function => "replaces",
                Part::Drill if known.iter().any(|s| same(s, &section)) => "replaces_drills",
                Part::Drill => "drills",
            };
            if let Some(list) = report[list].as_array_mut() {
                list.push(json!(section.name));
            }
        }
        report
    }

    /// A copy of what the base already says would miss later changes to it.
    pub(super) fn no_copies(&self) -> Result<()> {
        let mine: Vec<_> = self.source.lines().collect();
        let base: Vec<_> = self.base.lines().collect();
        let theirs = sections(&base);
        let (standard, custom) = (super::compile(&self.base)?, self.expand()?.compile()?);
        let says = |program: &Program, name: &str| {
            let function = program.functions.get(name);
            function.map(|function| json!(function.body))
        };
        for section in sections(&mine) {
            let target = theirs.iter().find(|other| same(other, &section));
            let copied = target.is_some_and(|target| match section.part {
                Part::Function => says(&standard, &section.name) == says(&custom, &section.name),
                Part::Drill => body(&base, target) == body(&mine, &section),
            });
            ensure!(
                !copied,
                "{} is the same as in the base app. Delete it here, so {} gets later changes to it.",
                section.name,
                self.name
            );
        }
        Ok(())
    }

    /// Point out that a failing drill of the base is theirs to replace.
    pub fn explain<T>(&self, title: &str, outcome: Result<T>) -> Result<T> {
        let find = |source: &str| {
            let lines: Vec<_> = source.lines().collect();
            let mut all = sections(&lines).into_iter();
            all.find(|s| s.part == Part::Drill && s.name == title)
        };
        let theirs = find(&self.base).is_some_and(|drill| drill.open);
        if outcome.is_ok() || !theirs || find(&self.source).is_some() {
            return outcome;
        }
        outcome.with_context(|| {
            format!(
                "The app's drill {title:?} does not fit {name}'s rule. It is `open`, so write {name}'s own in their file",
                name = self.name
            )
        })
    }

    /// What this customer replaced and left alone while the base changed it.
    /// They keep the old behavior, so a person should look.
    pub fn overtaken(&self, next: &Self) -> Vec<String> {
        let (was, now): (Vec<_>, Vec<_>) =
            (self.source.lines().collect(), next.source.lines().collect());
        let (old, new): (Vec<_>, Vec<_>) =
            (self.base.lines().collect(), next.base.lines().collect());
        let text = |lines: &[&str], wanted: &Section| {
            sections(lines)
                .iter()
                .find(|section| same(section, wanted))
                .map(|section| body(lines, section))
        };
        sections(&now)
            .into_iter()
            .filter(|section| {
                text(&old, section) != text(&new, section)
                    && text(&was, section) == text(&now, section)
            })
            .map(|section| match section.part {
                Part::Function => section.name,
                Part::Drill => format!("drill {:?}", section.name),
            })
            .collect()
    }

    /// Apply this customer's file to a base, which may be a newer release.
    pub fn onto(&self, base: &Bundle) -> Result<Bundle> {
        apply(&self.source, &format!("{}'s file", self.name), base)
    }

    /// The expanded program. Check it against the one a session says it runs.
    pub fn expand(&self) -> Result<Bundle> {
        self.expand_as(SourceKind::Application)
    }

    fn expand_as(&self, kind: SourceKind) -> Result<Bundle> {
        let (_, base) = names(header(&self.source).context("Expected a customer's file")?)?;
        let mut base = Bundle::stored(&self.base, &format!("{base}.shr"));
        base.kind = kind;
        self.onto(&base)
    }

    /// Both files have the limits of a program nobody has read yet.
    #[cfg(feature = "native")]
    pub(crate) fn check_candidate(&self) -> Result<()> {
        self.expand_as(SourceKind::Candidate).map(drop)
    }
}

fn same(left: &Section, right: &Section) -> bool {
    left.part == right.part && left.name == right.name
}

pub(super) fn apply(source: &str, file: &str, base: &Bundle) -> Result<Bundle> {
    let (name, _) = names(header(source).context("Expected a customer's file")?)?;
    ensure!(
        base.tenant.is_none() && header(&base.source).is_none(),
        "{name} must be based on an app, not on another customer's version."
    );
    let standard = base.compile().context("The base app does not compile")?;
    ensure!(
        standard.uses_layout,
        "Customer versions need a base written in the indented `app` syntax."
    );
    let lines: Vec<_> = source.lines().collect();
    let base_lines: Vec<_> = base.source.lines().collect();
    let mine = sections(&lines);
    let theirs = sections(&base_lines);
    // Everything at the first column must be a section or the header.
    let heads = heads(&lines);
    ensure!(
        heads.len() == mine.len() + 1,
        "A customer's file can hold only `fn` and `drill` declarations. Change the base app for anything else."
    );
    let mut swaps = vec![];
    let mut extra = vec![];
    let mut replaced = Names::new();
    for (index, section) in mine.iter().enumerate() {
        ensure!(!section.open, "Only the base app can declare `open`.");
        ensure!(
            !mine[..index].iter().any(|other| same(other, section)),
            "{} is declared twice.",
            section.name
        );
        let target = theirs.iter().find(|other| same(other, section));
        match (section.part, target) {
            (_, Some(target)) if target.open => {
                swaps.push((target.lines.clone(), section));
                if section.part == Part::Function {
                    replaced.insert(section.name.clone());
                }
            }
            (Part::Drill, None) => extra.push(section),
            (Part::Function, Some(_)) => bail!(
                "The base app does not let customers replace {}. Declare it `open fn {}` there first.",
                section.name,
                section.name
            ),
            (Part::Function, None) => {
                bail!("The base app has no open function {}.", section.name)
            }
            (Part::Drill, Some(_)) => bail!(
                "The base app's drill {:?} has to pass for every customer. Declare it `open drill` there to let a customer replace it.",
                section.name
            ),
        }
    }
    ensure!(
        !replaced.is_empty(),
        "{name} replaces nothing yet. Uncomment or add a function the base app declares `open`, or use the base app."
    );
    swaps.sort_by_key(|(range, _)| range.start);
    let mut out = String::new();
    let mut map = vec![];
    let place = |n: usize| {
        base.lines
            .get(n)
            .cloned()
            .unwrap_or_else(|| ("base".into(), n + 1))
    };
    let mut emit = |text: &str, from: (String, usize)| {
        out.push_str(text);
        out.push('\n');
        map.push(from);
    };
    let mut at = 0;
    for (range, section) in swaps {
        for (n, line) in base_lines.iter().enumerate().take(range.start).skip(at) {
            emit(line, place(n));
        }
        for n in section.lines.clone() {
            let open = if n == section.lines.start {
                "open "
            } else {
                ""
            };
            emit(&format!("{open}{}", lines[n]), (file.to_owned(), n + 1));
        }
        at = range.end;
    }
    for (n, line) in base_lines.iter().enumerate().skip(at) {
        emit(line, place(n));
    }
    for section in extra {
        emit("", (file.to_owned(), section.lines.start + 1));
        for n in section.lines.clone() {
            emit(lines[n], (file.to_owned(), n + 1));
        }
    }
    let result = Bundle {
        source: out,
        lines: map,
        tenant: Some(Tenant {
            name: name.to_owned(),
            source: source.to_owned(),
            base: base.source.clone(),
        }),
        kind: base.kind,
    };
    let custom = match result.compile() {
        Ok(custom) => custom,
        Err(error) => {
            // A caller in the base app would get the blame for a new input.
            for section in mine.iter().filter(|s| s.part == Part::Function) {
                let Some(target) = theirs.iter().find(|other| same(other, section)) else {
                    continue;
                };
                let (wanted, given) = (signature(&base_lines, target), signature(&lines, section));
                ensure!(
                    wanted == given,
                    "{file}:{}: {} must keep the inputs and result the base app declares: `{wanted}`.",
                    section.lines.start + 1,
                    section.name
                );
            }
            for section in &mine {
                let end = section.lines.end;
                ensure!(
                    !unfinished(lines[end - 1]),
                    "{file}:{end}: Near the end of {}: This line looks unfinished.",
                    section.name
                );
            }
            return Err(error);
        }
    };
    for name in &replaced {
        let (was, now) = (&standard.functions[name], &custom.functions[name]);
        ensure!(
            was.params == now.params && was.output == now.output,
            "{name} must keep the inputs and result the base app declares."
        );
        ensure!(
            now.needs.is_subset(&was.needs),
            "{name} can read only what the base app allows there. Remove {} from its needs.",
            now.needs
                .difference(&was.needs)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
        ensure!(
            now.fails.is_subset(&was.fails),
            "{name} can fail only in the ways the base app declares."
        );
        if let Some(how) = refuses(&custom, name, &mut Names::new()) {
            ensure!(
                refuses(&standard, name, &mut Names::new()).is_some(),
                "{name} {how}, so it could turn a decision away. It never does in the base app. Return an answer instead."
            );
        }
    }
    // The text was spliced. Prove that nothing else moved.
    let drills = mine.iter().filter(|section| section.part == Part::Drill);
    let drills: Names = drills.map(|section| section.name.clone()).collect();
    let (before, after) = (
        shared(&standard, &replaced, &drills),
        shared(&custom, &replaced, &drills),
    );
    ensure!(
        before == after,
        "{name}'s file changes more than the functions it replaces and its drills."
    );
    Ok(result)
}

/// A customer's file can share the base app's starting rows.
#[cfg(feature = "native")]
pub(super) fn base_path(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let source = std::fs::read_to_string(path).ok()?;
    let (_, base) = names(header(&source)?).ok()?;
    Some(path.with_file_name(format!("{base}.shr")))
}

/// A starting point for a customer's file, with the base's current answers.
/// They are comments, because a copy would miss every later change to the base.
pub fn starter(base: &Bundle, name: &str, module: &str) -> Result<String> {
    ensure!(
        base.tenant.is_none(),
        "This is already a customer's file. Use the base app."
    );
    ensure!(
        ident(name) && name.len() <= 48,
        "Use one word for the customer's name, such as Northwind. Letters, digits and _ are fine."
    );
    ensure!(ident(module), "The base app's file name must be one word.");
    let mut out = format!(
        "tenant {name} of {module}\n\n// Uncomment what is different for {name}. Delete the rest.\n"
    );
    let lines: Vec<_> = base.source.lines().collect();
    let open: Vec<_> = sections(&lines)
        .into_iter()
        .filter(|section| section.open)
        .collect();
    ensure!(
        open.iter().any(|section| section.part == Part::Function),
        "The base app lets customers replace nothing yet. Write `open fn` before a function there."
    );
    for section in open {
        out.push('\n');
        for (index, line) in lines[section.lines].iter().enumerate() {
            let line = if index == 0 {
                line.strip_prefix("open ").unwrap_or(line).trim_start()
            } else {
                line
            };
            out.push_str(format!("// {line}").trim_end());
            out.push('\n');
        }
    }
    Ok(out)
}

impl Bundle {
    /// A program that was already expanded, such as one kept in a session.
    pub fn stored(source: &str, label: &str) -> Self {
        Self {
            source: source.to_owned(),
            lines: (1..=source.lines().count())
                .map(|n| (label.to_owned(), n))
                .collect(),
            tenant: None,
            kind: SourceKind::Application,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::compile, *};

    const BASE: &str = r#"app Desk

table refunds { id: Int, cents: Int, paid: Bool }

open fn needs_second(cents: Int) -> Bool:
    return cents > 10000

// Every customer keeps this one.
fn label(cents: Int) -> Text:
    return "{cents} cents"

pub(web) spark pay(id: Int):
    needs refunds.write
    let r = refunds.get(id)
    require not needs_second(r.cents) else "A second person must approve this."
    refunds.update(id, paid: true)

page "Desk":
    needs refunds.read
    for r in refunds:
        text label(r.cents)
        button "Pay {r.id}" -> pay(r.id)
"#;

    fn base() -> Bundle {
        Bundle::stored(BASE, "desk.shr")
    }

    fn version(body: &str) -> Result<Bundle> {
        apply(
            &format!("tenant Northwind of desk\n\n{body}"),
            "northwind.shr",
            &base(),
        )
    }

    const RULE: &str = "fn needs_second(cents: Int) -> Bool:\n    return cents > 2500\n";

    #[test]
    fn a_rule_can_divide_by_a_number_it_names() {
        version("fn needs_second(cents: Int) -> Bool:\n    return cents / 100 > 25\n").unwrap();
    }

    #[test]
    fn a_customer_changes_one_open_function_and_nothing_else() {
        let bundle = version(RULE).unwrap();
        let custom = bundle.compile().unwrap();
        let standard = compile(BASE).unwrap();
        assert_ne!(
            json!(custom.functions["needs_second"].body),
            json!(standard.functions["needs_second"].body)
        );
        let mut replaced = Names::new();
        replaced.insert("needs_second".into());
        let none = Names::new();
        assert_eq!(
            shared(&standard, &replaced, &none),
            shared(&custom, &replaced, &none)
        );
        // The expanded program can be rebuilt from what a session keeps.
        let tenant = bundle.tenant.as_ref().unwrap();
        assert_eq!(tenant.expand().unwrap().source, bundle.source);
        assert_eq!(tenant.summary()["replaces"], json!(["needs_second"]));
    }

    #[test]
    fn errors_point_at_the_customers_own_line() {
        let error = version("fn needs_second(cents: Int) -> Bool:\n    return cents + 1\n")
            .err()
            .unwrap();
        assert!(
            format!("{error:#}").contains("northwind.shr:4"),
            "{error:#}"
        );
    }

    #[test]
    fn a_customer_cannot_reach_past_the_open_functions() {
        for (body, reason) in [
            ("", "replaces nothing"),
            (
                "fn label(cents: Int) -> Text:\n    return \"hi\"\n",
                "does not let customers replace label",
            ),
            (
                "fn other(cents: Int) -> Bool:\n    return true\n",
                "no open function other",
            ),
            ("table notes { id: Int }\n", "only `fn` and `drill`"),
            (
                "fn needs_second(dollars: Int) -> Bool:\n    return dollars > 25\n",
                "keep the inputs",
            ),
            (
                "fn needs_second(cents: Int) -> Bool:\n    needs refunds.read\n    return refunds.count() > 1\n",
                "Remove refunds.read",
            ),
            (
                "fn needs_second(cents: Int, id: Int) -> Bool:\n    return cents > id\n",
                "northwind.shr:3: needs_second must keep the inputs",
            ),
            (
                "fn needs_second(cents: Int) -> Bool:\n    require cents < 9 else \"No\"\n    return true\n",
                "needs_second uses `require`",
            ),
            (
                "fn needs_second(cents: Int) -> Bool:\n    return 100 / (cents - 14) > 2\n",
                "could turn a decision away",
            ),
            (
                &format!("{RULE}\ndrill \"Mine\":\n    expect \"9 cents\" ==\n"),
                "northwind.shr:7: Near the end of Mine: This line looks unfinished",
            ),
            (
                &format!(
                    "{RULE}\ndrill \"Mine\" {{\n  expect clear\n}} open scenario \"Free\" {{ expect clear }}\n"
                ),
                "more than the functions",
            ),
            (
                &format!(
                    "{RULE}\ndrill \"Mine\" {{\n  expect clear\n}} browser {{\n  description \"Mine\"\n  recovery \"a\" agent \"b\" digest \"{}\" omit 0\n}}\n",
                    "0".repeat(64)
                ),
                "more than the functions",
            ),
            (
                "open fn needs_second(cents: Int) -> Bool:\n    return true\n",
                "Only the base app can declare `open`",
            ),
            (&format!("{RULE}\n{RULE}"), "declared twice"),
        ] {
            let error = version(body).err().expect(body);
            assert!(format!("{error:#}").contains(reason), "{body}\n{error:#}");
        }
        // Closing the block early to add an operation leaves it unparseable
        // or changes the shared program. Both stop it.
        for body in [
            "fn needs_second(cents: Int) -> Bool { return true } pub(web) spark free(id: Int):\n    needs refunds.write\n    refunds.update(id, cents: 0)\n",
            "fn needs_second(cents: Int) -> Bool { return true } layer Extra = refunds.write\n",
            "fn needs_second(cents: Int) -> Bool { return true } struct Extra { id: Int }\n",
        ] {
            assert!(version(body).is_err(), "{body}");
        }
    }

    #[test]
    fn a_change_after_slashes_in_a_quote_still_counts() {
        let base = |site: &str| {
            let rule = "open fn label(cents: Int) -> Text:";
            BASE.replace("fn label(cents: Int) -> Text:", rule)
                .replace("{cents} cents", &format!("https://{site}/{{cents}}"))
        };
        let file = "tenant Northwind of desk\n\nfn label(cents: Int) -> Text:\n    return \"hi\"\n";
        let on = |site: &str| {
            let base = Bundle::stored(&base(site), "desk.shr");
            apply(file, "northwind.shr", &base).unwrap().tenant.unwrap()
        };
        assert_eq!(on("old").overtaken(&on("new")), ["label"]);
        assert_eq!(read("a \"//\\\"{\" { // }"), ("a \"//\\\"{\" { ", 1));
    }

    #[test]
    fn an_imported_module_can_reuse_a_name() {
        let helper = "module helper {\nfn needs_second(cents: Int) -> Bool {\n  return cents > 1\n}\n}\n\nopen fn needs_second";
        let base = Bundle::stored(&BASE.replace("open fn needs_second", helper), "desk.shr");
        let file = format!("tenant Northwind of desk\n\n{RULE}");
        apply(&file, "northwind.shr", &base).unwrap();
    }

    #[test]
    fn a_starting_file_is_comments_until_somebody_changes_it() {
        let text = starter(&base(), "Northwind", "desk").unwrap();
        assert!(text.contains("// fn needs_second(cents: Int) -> Bool:\n//     return"));
        let error = apply(&text, "northwind.shr", &base()).err().unwrap();
        assert!(error.to_string().contains("replaces nothing yet"));
        let copy = text.replace("// fn", "fn").replace("//     ", "    ");
        let tenant = apply(&copy, "northwind.shr", &base()).unwrap().tenant;
        let error = tenant.unwrap().no_copies().unwrap_err().to_string();
        assert!(error.contains("Delete it here"), "{error}");
        for name in ["Riverside School", "", "7up"] {
            let error = starter(&base(), name, "desk").unwrap_err().to_string();
            assert!(error.contains("one word"), "{error}");
        }
    }

    #[test]
    fn a_base_fix_under_a_replaced_function_is_pointed_out() {
        let tenant = version(RULE).unwrap().tenant.unwrap();
        let next = |base: String| Tenant {
            base,
            ..tenant.clone()
        };
        let other = next(BASE.replace("{cents} cents", "¢{cents}"));
        assert!(tenant.overtaken(&other).is_empty());
        let mut fixed = next(BASE.replace("cents > 10000", "cents >= 10000"));
        assert_eq!(tenant.overtaken(&fixed), ["needs_second"]);
        // Their own new version of it has already taken the change into account.
        fixed.source = fixed.source.replace("2500", "2501");
        assert!(tenant.overtaken(&fixed).is_empty());
        let closed = BASE.replace("open fn", "fn");
        let error = tenant.onto(&Bundle::stored(&closed, "desk.shr")).err();
        assert!(
            error
                .unwrap()
                .to_string()
                .contains("does not let customers")
        );
    }
}
