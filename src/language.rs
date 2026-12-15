use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Kind {
    Text,
    Int,
    Bool,
}

impl Kind {
    pub fn accepts(self, v: &Value) -> bool {
        match self {
            Self::Int => v
                .as_i64()
                .is_some_and(|i| i.unsigned_abs() <= 9_007_199_254_740_991),
            Self::Text => v.is_string(),
            Self::Bool => v.is_boolean(),
        }
    }
}

pub type Fields = Vec<(String, Kind)>;
pub type Names = BTreeSet<String>;
type Scope = BTreeMap<String, Kind>;

#[derive(Debug, Serialize)]
pub struct Program {
    #[serde(skip)]
    pub source: String,
    pub workspace: String,
    pub tables: BTreeMap<String, Fields>,
    pub effects: BTreeMap<String, Fields>,
    pub actions: BTreeMap<String, Action>,
    pub view: Option<View>,
}

#[derive(Debug, Serialize)]
pub struct View {
    pub name: String,
    pub table: String,
    pub title: String,
    pub subtitle: String,
    pub show: Vec<String>,
    pub labels: BTreeMap<String, String>,
    pub flags: BTreeMap<String, [String; 2]>,
    pub create: Option<String>,
    pub actions: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Action {
    pub channels: Names,
    pub params: Fields,
    pub needs: Names,
    pub body: Vec<Step>,
}

#[derive(Debug, Serialize)]
pub enum Step {
    Get(String, String, Expr),
    Require(Expr, Expr),
    Update(String, Expr, Assignments),
    Insert(String, Assignments),
    Emit(String, Assignments),
}

pub type Assignments = Vec<(String, Expr)>;

#[derive(Debug, Serialize)]
pub enum Expr {
    Value(Value),
    Ref(String),
    Template(Vec<Expr>),
    Compare(Box<Expr>, bool, Box<Expr>),
}

fn ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !matches!(s, "true" | "false" | "__proto__")
}

struct Parser<'a> {
    words: Vec<(usize, &'a str)>,
    pos: usize,
}

pub fn compile(source: &str) -> Result<Program> {
    let mut words = Vec::new();
    for (line, s) in source.lines().enumerate() {
        let mut rest = s.trim_start();
        while !rest.is_empty() && !rest.starts_with("//") {
            let end = if rest.starts_with('"') {
                let mut escaped = false;
                let end = rest
                    .char_indices()
                    .skip(1)
                    .find(|(_, c)| {
                        if escaped {
                            escaped = false;
                            return false;
                        }
                        if *c == '\\' {
                            escaped = true;
                        }
                        *c == '"'
                    })
                    .with_context(|| format!("Line {} · unterminated string", line + 1))?;
                end.0 + 1
            } else if rest.starts_with("==") || rest.starts_with("!=") {
                2
            } else {
                let n = rest
                    .bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                    .count();
                n.max(rest.chars().next().unwrap().len_utf8())
            };
            words.push((line + 1, &rest[..end]));
            rest = rest[end..].trim_start();
        }
    }
    words.push((source.lines().count().max(1), "<end>"));
    let mut parser = Parser { words, pos: 0 };
    let mut program = parser.program().with_context(|| {
        format!(
            "Line {} near `{}`",
            parser.words[parser.pos].0,
            parser.peek()
        )
    })?;
    program.source = source.to_owned();
    Ok(program)
}

impl Parser<'_> {
    fn peek(&self) -> &str {
        self.words[self.pos].1
    }
    fn take(&mut self) -> Result<String> {
        ensure!(self.peek() != "<end>", "Unexpected end of source");
        self.pos += 1;
        Ok(self.words[self.pos - 1].1.to_owned())
    }
    fn eat(&mut self, token: &str) -> bool {
        if self.peek() != token {
            return false;
        }
        self.pos += 1;
        true
    }
    fn expect(&mut self, token: &str) -> Result<()> {
        ensure!(self.eat(token), "Expected `{token}`");
        Ok(())
    }
    fn name(&mut self) -> Result<String> {
        ensure!(ident(self.peek()), "Expected an identifier");
        self.take()
    }
    fn path(&mut self) -> Result<String> {
        let root = self.name()?;
        self.expect(".")?;
        Ok(format!("{root}.{}", self.name()?))
    }
    fn list(&mut self, paths: bool) -> Result<Vec<String>> {
        let mut result = Vec::new();
        loop {
            let n = if paths { self.path()? } else { self.name()? };
            ensure!(!result.contains(&n), "Duplicate name {n}");
            result.push(n);
            if !self.eat(",") {
                return Ok(result);
            }
        }
    }
    fn fields(&mut self, table: bool) -> Result<Fields> {
        let (open, close) = if table { ("{", "}") } else { ("(", ")") };
        self.expect(open)?;
        let mut out = Fields::new();
        while !self.eat(close) {
            let name = self.name()?;
            ensure!(
                !out.iter().any(|(n, _)| n == &name),
                "Duplicate field {name}"
            );
            self.expect(":")?;
            let ty = match self.peek() {
                "Text" => Kind::Text,
                "Int" => Kind::Int,
                "Bool" => Kind::Bool,
                _ => bail!("Expected Int, Text or Bool"),
            };
            self.take()?;
            out.push((name, ty));
            if !self.eat(",") && !table && self.peek() != close {
                bail!("Expected comma")
            }
        }
        Ok(out)
    }
    fn program(&mut self) -> Result<Program> {
        self.expect("workspace")?;
        let mut p = Program {
            source: String::new(),
            workspace: self.name()?,
            tables: BTreeMap::new(),
            effects: BTreeMap::new(),
            actions: BTreeMap::new(),
            view: None,
        };
        self.expect("{")?;
        while self.eat("table") {
            let n = self.name()?;
            let fields = self.fields(true)?;
            ensure!(
                fields.contains(&("id".into(), Kind::Int)),
                "{n} requires id: Int"
            );
            ensure!(
                p.tables.insert(n.clone(), fields).is_none(),
                "Duplicate table {n}"
            );
        }
        ensure!(!p.tables.is_empty(), "Expected at least one table");
        while self.eat("effect") {
            let n = self.path()?;
            ensure!(
                !p.tables.contains_key(n.split_once('.').unwrap().0),
                "Effect namespace overlaps a table"
            );
            ensure!(
                p.effects.insert(n.clone(), self.fields(false)?).is_none(),
                "Duplicate effect {n}"
            );
        }
        while self.eat("expose") {
            let channels = self.list(false)?;
            for c in &channels {
                ensure!(
                    matches!(c.as_str(), "web" | "cli" | "agent"),
                    "Unknown channel {c}"
                );
            }
            self.expect("action")?;
            let name = self.name()?;
            let params = self.fields(false)?;
            self.expect("needs")?;
            let needs: Names = self.list(true)?.into_iter().collect();
            for need in &needs {
                let (table, access) = need.split_once('.').unwrap();
                ensure!(
                    p.effects.contains_key(need)
                        || (p.tables.contains_key(table) && matches!(access, "read" | "write")),
                    "Unknown capability {need}"
                );
            }
            let body = self
                .body(&p, &needs, &params)
                .with_context(|| format!("In action {name}"))?;
            let action = Action {
                channels: channels.into_iter().collect(),
                params,
                needs,
                body,
            };
            ensure!(
                p.actions.insert(name.clone(), action).is_none(),
                "Duplicate action {name}"
            );
        }
        if self.eat("view") {
            p.view = Some(self.view(&p)?);
        }
        self.expect("}")?;
        ensure!(self.peek() == "<end>", "Unexpected trailing input");
        Ok(p)
    }

    fn view(&mut self, p: &Program) -> Result<View> {
        let name = self.name()?;
        self.expect("from")?;
        let table = self.name()?;
        let columns = p
            .tables
            .get(&table)
            .with_context(|| format!("Unknown table {table}"))?;
        self.expect("{")?;
        self.expect("title")?;
        let title = self.name()?;
        self.expect("subtitle")?;
        let subtitle = self.name()?;
        self.expect("show")?;
        let show = self.list(false)?;
        for field in [&title, &subtitle].into_iter().chain(&show) {
            ensure!(
                columns.iter().any(|(n, _)| n == field),
                "Unknown {table} field {field}"
            );
        }
        let create = if self.eat("create") {
            Some(self.name()?)
        } else {
            None
        };
        self.expect("actions")?;
        let actions = self.list(false)?;
        for item in actions.iter().chain(&create) {
            let def = p
                .actions
                .get(item)
                .with_context(|| format!("Unknown action {item}"))?;
            ensure!(def.channels.contains("web"), "{item} must expose web");
            if actions.contains(item) {
                ensure!(
                    def.params.contains(&("id".into(), Kind::Int)),
                    "{item} needs id: Int for row selection"
                );
            }
        }
        let mut labels = BTreeMap::new();
        let mut flags = BTreeMap::new();
        while matches!(self.peek(), "flag" | "label") {
            if self.eat("flag") {
                let field = self.name()?;
                ensure!(
                    columns.contains(&(field.clone(), Kind::Bool)) && show.contains(&field),
                    "Expected a visible Bool field"
                );
                let yes: String = serde_json::from_str(&self.take()?)?;
                let no: String = serde_json::from_str(&self.take()?)?;
                ensure!(flags.insert(field, [yes, no]).is_none(), "Duplicate flag");
            } else {
                self.expect("label")?;
                let key = self.path()?;
                let (action, arg) = key.split_once('.').unwrap();
                ensure!(
                    actions.iter().chain(&create).any(|n| n == action)
                        && p.actions[action].params.iter().any(|(n, _)| n == arg),
                    "Unknown input {key}"
                );
                let text: String = serde_json::from_str(&self.take()?)?;
                ensure!(labels.insert(key, text).is_none(), "Duplicate input label");
            }
        }
        self.expect("}")?;
        Ok(View {
            labels,
            flags,
            name,
            table,
            title,
            subtitle,
            show,
            create,
            actions,
        })
    }

    fn body(&mut self, p: &Program, needs: &Names, params: &Fields) -> Result<Vec<Step>> {
        self.expect("{")?;
        let mut scope: Scope = params.iter().cloned().collect();
        let mut body = vec![];
        while !self.eat("}") {
            let step = if self.eat("let") {
                let binding = self.name()?;
                ensure!(
                    !scope.contains_key(&binding) && !scope.contains_key(&format!("{binding}.id")),
                    "Duplicate binding {binding}"
                );
                self.expect("=")?;
                let table = self.name()?;
                let fields = p
                    .tables
                    .get(&table)
                    .with_context(|| format!("Unknown table {table}"))?;
                ensure!(
                    needs.contains(&format!("{table}.write"))
                        || needs.contains(&format!("{table}.read")),
                    "Must declare {table}.read or {table}.write"
                );
                self.expect(".")?;
                self.expect("get")?;
                self.expect("(")?;
                let key = self.expr(&scope, Kind::Int)?;
                self.expect(")")?;
                scope.extend(fields.iter().map(|(n, t)| (format!("{binding}.{n}"), *t)));
                Step::Get(binding, table, key)
            } else if self.eat("require") {
                let pred = self.expr(&scope, Kind::Bool)?;
                self.expect("else")?;
                Step::Require(pred, self.expr(&scope, Kind::Text)?)
            } else if self.eat("emit") {
                let name = self.path()?;
                let signature = p
                    .effects
                    .get(&name)
                    .with_context(|| format!("Unknown effect {name}"))?;
                ensure!(needs.contains(&name), "Must declare {name}");
                self.expect("(")?;
                let mut args = vec![];
                for (k, ty) in signature {
                    if !args.is_empty() {
                        self.expect(",")?;
                    }
                    args.push((k.clone(), self.expr(&scope, *ty)?));
                }
                self.expect(")")?;
                Step::Emit(name, args)
            } else {
                let table = self.name()?;
                let fields = p
                    .tables
                    .get(&table)
                    .with_context(|| format!("Unknown statement or table {table}"))?;
                ensure!(
                    needs.contains(&format!("{table}.write")),
                    "Must declare {table}.write"
                );
                self.expect(".")?;
                let insert = self.eat("insert");
                if !insert {
                    self.expect("update")?;
                }
                self.expect("(")?;
                let id = if insert {
                    None
                } else {
                    let id = self.expr(&scope, Kind::Int)?;
                    self.expect(",")?;
                    Some(id)
                };
                let mut args = Assignments::new();
                loop {
                    let field = self.name()?;
                    ensure!(insert || field != "id", "Row IDs cannot change");
                    ensure!(
                        !args.iter().any(|(k, _)| k == &field),
                        "Duplicate field {field}"
                    );
                    let ty = fields
                        .iter()
                        .find(|(k, _)| k == &field)
                        .with_context(|| format!("Unknown {table} field {field}"))?
                        .1;
                    self.expect(":")?;
                    args.push((field, self.expr(&scope, ty)?));
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(")")?;
                if let Some(id) = id {
                    Step::Update(table, id, args)
                } else {
                    ensure!(
                        args.len() == fields.len(),
                        "Insert must set every {table} field"
                    );
                    Step::Insert(table, args)
                }
            };
            body.push(step);
        }
        ensure!(!body.is_empty(), "Empty action");
        Ok(body)
    }

    fn expr(&mut self, scope: &Scope, expected: Kind) -> Result<Expr> {
        let (left, kind) = self.atom(scope)?;
        if matches!(self.peek(), "==" | "!=") {
            ensure!(expected == Kind::Bool, "Comparison returns Bool");
            let equal = self.take()? == "==";
            let (right, other) = self.atom(scope)?;
            ensure!(kind == other, "Cannot compare {kind:?} and {other:?}");
            Ok(Expr::Compare(Box::new(left), equal, Box::new(right)))
        } else {
            ensure!(expected == kind, "Expected {expected:?}, got {kind:?}");
            Ok(left)
        }
    }

    fn atom(&mut self, scope: &Scope) -> Result<(Expr, Kind)> {
        if self.peek().starts_with('"') {
            let value: String = serde_json::from_str(&self.take()?)?;
            let mut text = value.as_str();
            let mut parts = vec![];
            while let Some((prefix, tail)) = text.split_once('{') {
                let (key, rest) = tail.split_once('}').context("Unclosed interpolation")?;
                ensure!(scope.contains_key(key), "Unknown value {key}");
                parts.push(Expr::Value(prefix.into()));
                parts.push(Expr::Ref(key.into()));
                text = rest;
            }
            parts.push(Expr::Value(text.into()));
            return Ok((Expr::Template(parts), Kind::Text));
        }
        if matches!(self.peek(), "true" | "false") {
            return Ok((Expr::Value((self.take()? == "true").into()), Kind::Bool));
        }
        if self
            .peek()
            .starts_with(|c: char| c.is_ascii_digit() || c == '-')
        {
            let sign = if self.eat("-") { -1 } else { 1 };
            let n: Value = (sign * self.take()?.parse::<i64>()?).into();
            ensure!(Kind::Int.accepts(&n), "Integer out of range");
            return Ok((Expr::Value(n), Kind::Int));
        }
        let mut name = self.name()?;
        if self.eat(".") {
            name.push('.');
            name.push_str(&self.name()?);
        }
        let kind = *scope
            .get(&name)
            .with_context(|| format!("Unknown value {name}"))?;
        Ok((Expr::Ref(name), kind))
    }
}
