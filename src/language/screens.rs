//! Screens are pure projections of application state. The action behind a
//! button or form is checked here, then matched against the visible choices on play.
use super::{
    columns::{self, Makes, Within},
    expressions::{ContextTypes, inside, listed},
    *,
};
use crate::address;

#[derive(Debug, Default)]
pub struct Example {
    pub location: Location,
    pub choices: Vec<(Location, String, Assignments)>,
    pub expected: BTreeMap<String, (Location, Expr)>,
}

#[derive(Debug, Serialize)]
pub struct Screen {
    pub title: String,
    pub needs: Names,
    pub body: Vec<Step>,
}

#[derive(Debug, Serialize)]
pub struct Component {
    pub params: Fields,
    pub needs: Names,
    pub body: Vec<Step>,
    #[serde(skip)]
    pub(super) makes: Makes,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Normal,
    Accent,
    Muted,
    Good,
    Warning,
    Danger,
}

/// A tone, or one that only counts while something is true.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Toned {
    Always(Tone),
    When(Tone, Expr),
}

#[derive(Debug, Serialize)]
pub enum Display {
    Audience(String, Vec<Step>),
    Group(String, Toned, Vec<Step>),
    Section(String, Vec<Step>),
    Copy(String, Expr, Toned),
    Link(Expr, String, Toned),
    /// A link out of the app, such as to `mailto:{client.email}`.
    Address(Expr, Expr, Toned),
    Image(String, Expr),
    Rule,
    /// The names of the columns, and the rows.
    Table(Vec<Expr>, Vec<Step>),
    /// A value for each column, and what stands at the end of the line.
    Row(Vec<Expr>, Toned, Vec<Step>),
    Fact(Expr, Expr, Toned),
    Evidence(String, Expr),
    Metric(Expr, Expr, Option<Expr>, Toned),
    Bar {
        name: Expr,
        from: Expr,
        to: Expr,
        of: Expr,
        unit: Option<Expr>,
        tone: Toned,
        #[serde(skip_serializing_if = "Option::is_none")]
        decimals: Option<u32>,
    },
    /// A metric that shows 1250 as 12.50, as 1,250 kg or as € 12.50.
    Amount {
        name: Expr,
        value: Expr,
        origin: Option<Expr>,
        #[serde(skip_serializing_if = "Option::is_none")]
        decimals: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        unit: Option<Expr>,
        tone: Toned,
    },
    /// Something with a name of its own to open, pick, look through or print.
    /// What is visible in it is up to whoever looks, so nothing is stored.
    Named(String, Expr, Vec<Step>),
    /// A button that puts a text on the clipboard, and that text.
    Clip(Expr, Expr),
    /// Tell whoever this page is for, once it is there for them. It isn't on
    /// the page itself.
    Notify(Expr),
    /// A button that gives a file with one table, and the name of that file.
    /// Its body is only worked out for somebody who asks.
    Save {
        label: Expr,
        name: Expr,
        /// Put `;` between the columns, and a comma in 12,50.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        semicolon: bool,
        body: Vec<Step>,
    },
    Button {
        label: Expr,
        detail: Option<Expr>,
        action: String,
        args: Assignments,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        fields: Vec<(String, Kind, Expr)>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        defaults: Assignments,
        #[serde(skip_serializing_if = "Option::is_none")]
        confirm: Option<Expr>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tone: Option<Toned>,
        /// The button that matters most on a page.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        primary: bool,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        inputs: BTreeMap<String, Input>,
    },
    Use(String, Assignments),
}

/// What a field of a form says besides its label and its first value.
#[derive(Debug, Default, Serialize)]
pub struct Input {
    /// Text that can stay empty. A type such as `Date?` says so by itself.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Source>,
    /// The endings of the files it takes. The text in one becomes the value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file: Vec<String>,
    /// The column with texts that somebody can pick instead of typing one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggest: Option<Source>,
}

/// What can follow the label of a `field`.
const FIELD: [&str; 7] = [
    "default", "optional", "decimals", "lines", "from", "suggest", "file",
];

impl Input {
    fn plain(&self) -> bool {
        !self.optional
            && self.decimals.is_none()
            && self.lines.is_none()
            && self.from.is_none()
            && self.file.is_empty()
            && self.suggest.is_none()
    }
}

/// The rows somebody can pick from, and the columns that name them.
#[derive(Debug, Serialize)]
pub struct Source {
    pub table: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Filter>,
    pub show: Vec<String>,
}

/// How to write an address on the web that is always the same.
fn steady(url: &str) -> &'static str {
    if external_link(url).is_ok() {
        "Write `external` before an address that is always the same, as in `link \"Help\" external \"https://example.com/help\"`."
    } else if url.contains('{') {
        "Write `to` before an address with a value in it, as in `link \"Order\" to \"https://example.com/orders/{id}\"`."
    } else {
        "Keep an address with `?` or `#` in a `let`, and write that name after `to`."
    }
}

impl Parser<'_> {
    pub(super) fn example(&mut self, p: &mut Program) -> Result<()> {
        let location = self.position();
        self.expect("example")?;
        let start = self.pos;
        let name: String =
            serde_json::from_str(self.plain()?).context("Give the example a quoted name")?;
        ensure!(!name.trim().is_empty(), "Empty example name");
        let mut example = Example {
            location,
            ..Default::default()
        };
        let contract = Contract::default();
        let cx = ContextTypes {
            program: p,
            contract: &contract,
            scope: Cow::Owned(Scope::new()),
        };
        self.expect("{")?;
        while !self.eat("}") {
            let here = self.position();
            if self.eat("expect") {
                let metric: String =
                    serde_json::from_str(self.plain()?).context("Expected a metric name")?;
                self.expect("==")?;
                let target = self.expr(&cx, &Kind::Int)?;
                ensure!(
                    example
                        .expected
                        .insert(metric.clone(), (here, target))
                        .is_none(),
                    "Duplicate expectation for {metric}"
                );
            } else {
                ensure!(
                    example.expected.is_empty(),
                    "Place expectations after all decisions"
                );
                let action = self.name()?;
                self.site(self.pos - 1, Operation::Choose, &action);
                let Some(def) = p.actions.get(&action) else {
                    self.pos -= 1;
                    bail!("{}", self.unknown_action(p, &action));
                };
                ensure!(
                    def.channels.contains("web") && !def.workflow,
                    "Expected a web action in {name}"
                );
                example
                    .choices
                    .push((here, action, self.args(&cx, &def.params)?));
            }
        }
        ensure!(
            !example.choices.is_empty(),
            "Example {name} needs a decision"
        );
        ensure!(
            !example.expected.is_empty(),
            "Example {name} needs an expected metric"
        );
        self.declaration(start, "example", &name);
        ensure!(
            p.examples.insert(name.clone(), example).is_none(),
            "Duplicate example {name}"
        );
        Ok(())
    }

    pub(super) fn screen_item(&mut self, p: &mut Program) -> Result<()> {
        let component = self.take()? == "component";
        let start = self.pos;
        let (name, params) = if component {
            let n = self.name()?;
            ensure!(
                n.starts_with(|c: char| c.is_ascii_uppercase()),
                "Component names must start with a capital letter"
            );
            let n = self.qualify(&n);
            ensure!(!p.components.contains_key(&n), "Duplicate component {n}");
            (n, self.params(p)?)
        } else {
            ensure!(
                p.screen.is_none(),
                p.wording("Only one screen per workspace", "Only one page per app")
            );
            let Ok(title) = serde_json::from_str::<String>(self.plain()?) else {
                self.pos -= 1;
                bail!(p.wording(
                    "Give the screen a quoted title",
                    "Give the page a quoted title, as in `page \"Inbox\":`"
                ));
            };
            ensure!(
                !title.trim().is_empty(),
                "Empty {} title",
                p.wording("screen", "page")
            );
            (title, vec![])
        };
        let mut c = self.contract(p)?;
        ensure!(
            c.fails.is_empty(),
            "{} and components cannot declare failures",
            p.wording("Screens", "Pages")
        );
        for cap in &c.needs {
            ensure!(
                cap.strip_suffix(".read")
                    .is_some_and(|table| p.tables.contains_key(table)),
                "{} and components can only request table reads, got {cap}. What they read needs no line here",
                p.wording("Screens", "Pages")
            );
        }
        c.takes(&params);
        c.rendering = true;
        self.within = match component {
            true => Within::Component(Makes::Nothing),
            false => Within::Page,
        };
        let body = self
            .block(p, &c, Cow::Owned(inside(p, &params)))
            .with_context(|| format!("In {name}"))?;
        ensure!(
            !body.is_empty(),
            "Empty {} or component",
            p.wording("screen", "page")
        );
        self.declaration(start, if component { "component" } else { "screen" }, &name);
        let within = std::mem::take(&mut self.within);
        if component {
            p.components.insert(
                name,
                Component {
                    params,
                    needs: c.uses(),
                    body,
                    makes: match within {
                        Within::Component(makes) => makes,
                        _ => Makes::Nothing,
                    },
                },
            );
        } else {
            p.screen = Some(Screen {
                title: name,
                needs: c.uses(),
                body,
            });
        }
        Ok(())
    }

    /// `tone danger`, or `tone danger if late > 0`.
    pub(super) fn tone(&mut self, cx: &ContextTypes) -> Result<Toned> {
        if !self.eat("tone") {
            return Ok(Toned::Always(Tone::Normal));
        }
        ensure!(
            self.peek() != "if",
            "Say which tone first, as in `tone danger if late > 0`"
        );
        let tone = match self.identifier()? {
            "normal" => Tone::Normal,
            "accent" => Tone::Accent,
            "muted" => Tone::Muted,
            "good" => Tone::Good,
            "warning" => Tone::Warning,
            "danger" => Tone::Danger,
            invalid => {
                let more = matches!(self.peek(), "." | "?" | "(" | "==" | "!=" | ">" | "<");
                self.pos -= 1;
                ensure!(
                    !more,
                    "Unknown tone {invalid}. Write a condition after it, as in `tone danger if late > 0`."
                );
                let advice = hints::instead(invalid);
                ensure!(advice.is_empty(), "Unknown tone {invalid}.{advice}");
                bail!("Unknown tone {invalid}. Use normal, accent, muted, good, warning or danger")
            }
        };
        // An `if` on the next line has nothing to do with it.
        if self.peek() != "if" || self.words[self.pos].0 != self.words[self.pos - 1].0 {
            return Ok(Toned::Always(tone));
        }
        self.take()?;
        let condition = self.expr(cx, &Kind::Bool)?;
        ensure!(
            !matches!(self.peek(), "else" | "tone"),
            "A part has one tone with one `if`, and looks normal otherwise. Write the part in an `if` and in its `else` for a second tone."
        );
        Ok(Toned::When(tone, condition))
    }

    /// The tone at the end of a statement. Between the braces of an older
    /// program, an `if` with a block after it is the next statement.
    fn ending(&mut self, cx: &ContextTypes) -> Result<Toned> {
        let (start, sites) = (self.pos, self.sites());
        let toned = self.tone(cx)?;
        match toned {
            Toned::When(tone, _) if self.peek() == "{" => {
                self.pos = start + 2;
                self.forget(sites);
                Ok(Toned::Always(tone))
            }
            toned => Ok(toned),
        }
    }

    /// `decimals 2` next to an amount in cents.
    fn decimals(&mut self) -> Result<Option<u32>> {
        if !self.eat("decimals") {
            return Ok(None);
        }
        let digits = self.take()?.parse().ok();
        let digits = digits.filter(|digits| (1..=6).contains(digits));
        digits
            .context("Write how many digits follow the point, from 1 to 6, as in `decimals 2`")
            .map(Some)
    }

    /// Where a link goes outside of the app. Only the start has to be known.
    fn address(&mut self, cx: &ContextTypes) -> Result<Expr> {
        let start = self.pos;
        let to = self.expr(cx, &Kind::Text)?;
        let end = std::mem::replace(&mut self.pos, start);
        if let Expr::Template(parts) = &to
            && let Some(Expr::Value(Value::String(text))) = parts.first()
        {
            ensure!(
                address::kind(text).is_some() || text.is_empty() && parts.len() > 1,
                "Start with `https://`, `mailto:` or `tel:`, as in `link \"Write to them\" to \"mailto:{{client.email}}\"`"
            );
            if let [_] = parts.as_slice() {
                ensure!(!text.starts_with("https://"), "{}", steady(text));
                let whole = address::address(&[address::Part::Fixed(text.clone())]);
                ensure!(
                    whole.is_some(),
                    "Write all of this address. It goes nowhere."
                );
            }
        }
        self.pos = end;
        Ok(to)
    }

    /// `decimals 2 unit "EUR"` in any order. Where `wide`, it can go on in the
    /// next line. Otherwise a `var` called `unit` can be there.
    fn measure(&mut self, cx: &ContextTypes, wide: bool) -> Result<(Option<u32>, Option<Expr>)> {
        let mut decimals = self.decimals()?;
        let near = wide || self.words[self.pos].0 == self.words[self.pos - 1].0;
        let unit = (near && self.eat("unit"))
            .then(|| self.expr(cx, &Kind::Text))
            .transpose()?;
        if decimals.is_none() {
            decimals = self.decimals()?;
        }
        Ok((decimals, unit))
    }

    /// What to say about something else in a form.
    fn no_field(&self) -> String {
        let word = self.peek();
        if self.words[self.pos].0 == self.words[self.pos - 1].0 {
            let near = hints::near(word, FIELD);
            return match near.is_empty() {
                true => "Expected `field`. What follows a label is `default`, `optional`, `decimals`, `lines`, `from`, `suggest` or `file`.".into(),
                false => format!("Unknown word {word}.{near}"),
            };
        }
        let near = hints::near(word, ["field", "bind"]);
        if !near.is_empty() {
            return format!("Expected `field`.{near}");
        }
        let place = match word {
            "input" | "textarea" | "select" | "checkbox" => {
                return "Write `field name \"Name\"`. Its type in the spark decides what people get."
                    .into();
            }
            "if" | "for" => "around the whole form",
            _ => "above the form",
        };
        format!("A form only has a `field` or a `bind` on each line. Put `{word}` {place}.")
    }

    /// One `field` of a form, after its name.
    fn field(
        &mut self,
        cx: &ContextTypes,
        name: &str,
        ty: &Kind,
    ) -> Result<(Expr, Option<Expr>, Input)> {
        let kind = ty.inner();
        ensure!(
            matches!(kind, Kind::Int | Kind::Text | Kind::Bool)
                || kind.dated()
                || matches!(kind, Kind::Named(n) if matches!(cx.program.types[n], Definition::Enum(_))),
            "Field {name} must be Int, Text, Bool, Date, Time, DateTime or an enum. Use bind for {ty:?}."
        );
        let label = self.expr(cx, &Kind::Text)?;
        let no_default =
            "Somebody chooses the file, so it has no `default`. Leave out one of the two.";
        let mut input = Input::default();
        let mut default = None;
        loop {
            let (word, again) = match self.peek() {
                "default" => ("default", default.is_some()),
                "optional" => ("optional", input.optional),
                "decimals" => ("decimals", input.decimals.is_some()),
                "lines" => ("lines", input.lines.is_some()),
                "from" => ("from", input.from.is_some()),
                "file" => ("file", !input.file.is_empty()),
                "suggest" => ("suggest", input.suggest.is_some()),
                _ => break,
            };
            ensure!(!again, "Repeated {word}");
            match word {
                "default" => {
                    ensure!(input.file.is_empty(), no_default);
                    self.take()?;
                    default = Some(self.suggested(cx, ty)?);
                }
                "optional" => {
                    ensure!(
                        *kind == Kind::Text || ty.optional(),
                        "Make the type of {name} `{ty:?}?`, so that it can be none"
                    );
                    self.take()?;
                    input.optional = true;
                }
                "decimals" => {
                    ensure!(*kind == Kind::Int, "Only an Int has `decimals`");
                    input.decimals = self.decimals()?;
                }
                "lines" => {
                    ensure!(*kind == Kind::Text, "Only a Text has `lines`");
                    self.take()?;
                    let lines = self.take()?.parse().ok();
                    let lines = lines.filter(|lines| (1..=40).contains(lines));
                    input.lines = Some(lines.context("Write how many lines, from 1 to 40")?);
                }
                "file" => {
                    ensure!(
                        *kind == Kind::Text,
                        "A file is a Text. {name} is {ty:?}, so make it a Text, and read what is in it in the spark."
                    );
                    ensure!(default.is_none(), no_default);
                    self.take()?;
                    input.file = self.endings()?;
                }
                "suggest" => {
                    ensure!(
                        *kind == Kind::Text,
                        "Only a Text can `suggest` what to type. Write `from` to pick a row, as in `field client \"Client\" from clients show name`."
                    );
                    self.take()?;
                    input.suggest = Some(self.used(cx)?);
                }
                _ => {
                    ensure!(
                        *kind == Kind::Int,
                        "A row is picked by its ID, which is an Int. {name} is {ty:?}.{}",
                        match kind {
                            Kind::Text =>
                                " To pick from texts, write a column, as in `suggest tools.name`.",
                            _ => "",
                        }
                    );
                    self.take()?;
                    input.from = Some(self.source(cx)?);
                }
            }
            ensure!(
                input.from.is_none() || input.decimals.is_none(),
                "A row has no `decimals`"
            );
            ensure!(
                input.suggest.is_none() || input.lines.is_none() && input.file.is_empty(),
                "A field with `suggest` is one line that people type, so leave out {}",
                if input.lines.is_some() {
                    "`lines`"
                } else {
                    "`file`"
                }
            );
        }
        Ok((label, default, input))
    }

    /// `csv, txt` after `file`.
    fn endings(&mut self) -> Result<Vec<String>> {
        let mut endings: Vec<String> = vec![];
        loop {
            let ending = self.peek();
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
            let here = self.words[self.pos].0 == self.words[self.pos - 1].0;
            ensure!(
                here && !FIELD.contains(&ending) && !ending.is_empty() && ending.chars().all(plain),
                "Write how the name of the file ends, without a dot or quotes, as in `file csv, txt`"
            );
            match ending {
                "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" | "numbers" => bail!(
                    "A page can't read a spreadsheet, only the text of a file. Write `file csv`, and ask people to save it as CSV first."
                ),
                "pdf" | "png" | "jpg" | "jpeg" | "gif" | "zip" | "doc" | "docx" => bail!(
                    "There is no text in a {ending} file that a page can read. Write the ending of a text file, as in `file csv, txt`."
                ),
                _ => ensure!(!endings.iter().any(|it| it == ending), "Repeated {ending}"),
            }
            endings.push(self.take()?.to_owned());
            if !self.eat(",") {
                return Ok(endings);
            }
        }
    }

    /// What a field starts with. One that is none starts empty.
    fn suggested(&mut self, cx: &ContextTypes, ty: &Kind) -> Result<Expr> {
        let start = self.pos;
        let (value, kind) = self.infer(cx, 0)?;
        if *ty == kind || Kind::Optional(Box::new(ty.inner().clone())).takes(&kind) {
            return Ok(value);
        }
        self.pos = start;
        self.expr(cx, ty)
    }

    /// `tools.name`, or `tools(lent: false).name`.
    fn used(&mut self, cx: &ContextTypes) -> Result<Source> {
        let word = self.peek();
        ensure!(
            identifier_token(word) && word != "from" && !cx.program.types.contains_key(word),
            "Name a column of a table, as in `suggest tools.name`. A list that is always the same is an `enum`."
        );
        let (table, fields, filters) = self.picked(cx)?;
        let example = "Name one column after it, as in `suggest tools.name`";
        ensure!(self.peek() != "show" && self.eat("."), example);
        let start = self.pos;
        let (column, ty) = self.column(&table, fields)?;
        self.pos = match *ty.inner() == Kind::Text {
            true => self.pos,
            false => start,
        };
        ensure!(
            self.pos > start,
            "{column} is {ty:?}. Only a Text column has words to suggest."
        );
        Ok(Source {
            table,
            filters,
            show: vec![column],
        })
    }

    /// The table that a list comes from, and which of its rows.
    fn picked<'f>(&mut self, cx: &ContextTypes<'f>) -> Result<(String, &'f Fields, Vec<Filter>)> {
        let start = self.pos;
        let table = self.name()?;
        let fields = cx.read_table(&table).inspect_err(|_| self.pos = start)?;
        self.site(start, Operation::Scan, &table);
        let filters = if self.eat("(") {
            self.filters(cx, &table, fields)?
        } else {
            vec![]
        };
        Ok((table, fields, filters))
    }

    /// `clients show name`, or `clients(archived: false) show name`.
    fn source(&mut self, cx: &ContextTypes) -> Result<Source> {
        let start = self.pos;
        let (table, fields, filters) = self.picked(cx)?;
        ensure!(
            self.peek() != "where",
            "Put conditions between brackets, as in `from {table}(archived: false) show …`"
        );
        if !self.eat("show") {
            // What is missing belongs to this line, not to the next one.
            self.pos = start;
            let column = (fields.iter())
                .find(|(_, ty)| *ty == Kind::Text)
                .or_else(|| fields.iter().next())
                .map_or("name", |(column, _)| column);
            bail!("Say which columns name a row, as in `from {table} show {column}`");
        }
        let mut show = vec![];
        loop {
            let here = self.pos;
            let (column, ty) = self.column(&table, fields)?;
            if matches!(ty.inner(), Kind::Vector(_) | Kind::Revision)
                || matches!(ty.inner(), Kind::Named(n) if !matches!(cx.program.types[n], Definition::Enum(_)))
            {
                self.pos = here;
                bail!("{column} has no short form to show in a list");
            }
            show.push(column);
            if !self.eat(",") {
                break;
            }
        }
        Ok(Source {
            table,
            filters,
            show,
        })
    }

    /// Whether the program has a component of that name. It was there first.
    fn own_part(&self, cx: &ContextTypes, name: &str) -> bool {
        let names = [self.qualify(name), name.to_owned()];
        names
            .iter()
            .any(|name| cx.program.components.contains_key(name))
    }

    pub(super) fn display(&mut self, cx: &ContextTypes) -> Result<Display> {
        let start = self.pos;
        let kind = self.dotted()?;
        ensure!(
            matches!(self.within, Within::Tabs) == (kind == "tab"),
            "Put everything in `tabs` under a `tab \"Name\"`, and every `tab` in `tabs`"
        );
        let values = kind == "row" && self.has_values();
        let here = self.belongs(cx, &kind, values);
        here.inspect_err(|_| self.pos = start)?;
        Ok(match kind.as_str() {
            "section" => {
                let name: String =
                    serde_json::from_str(self.plain()?).context("Use a quoted section name")?;
                Display::Section(section_id(&name)?, self.inside_of(cx, Within::Page)?)
            }
            "table" => self.table(cx)?,
            "row" if values => self.values(cx)?,
            "stack" | "row" | "grid" | "split" | "panel" | "notice" | "header" | "nav"
            | "footer" => {
                let tone = self.tone(cx)?;
                ensure!(
                    kind != "grid" || self.peek() == "{",
                    "`grid:` makes as many columns as fit, and takes no words. For columns with names, write `table \"What\", \"Price\":`."
                );
                let body = self.inside_of(cx, Within::Page)?;
                Display::Group(kind, tone, body)
            }
            "tabs" => {
                let body = self.inside_of(cx, Within::Tabs)?;
                Display::Group(kind, Toned::Always(Tone::Normal), body)
            }
            "tab" | "details" | "search" | "print" => {
                let example = if kind == "print" {
                    "Print the invoice"
                } else {
                    "Closed"
                };
                ensure!(
                    self.peek() != "{",
                    "Give it a name, as in `{kind} \"{example}\":`"
                );
                let label = self.expr(cx, &Kind::Text)?;
                ensure!(
                    kind != "print" || matches!(self.peek(), "{" | "tone"),
                    "`print \"{example}\":` puts what is in it on paper. Show a value with `text` or `fact`."
                );
                let body = self.inside_of(cx, Within::Page)?;
                Display::Named(kind, label, body)
            }
            "audience" => {
                let channel = self.name()?;
                ensure!(
                    matches!(
                        channel.as_str(),
                        "web" | "agent" | "cli" | "online" | "offline"
                    ),
                    "Expected audience web, agent, cli, online or offline"
                );
                Display::Audience(
                    channel,
                    self.block(cx.program, cx.contract, Cow::Borrowed(&cx.scope))?,
                )
            }
            "title" | "heading" | "label" | "text" | "caption" | "badge" | "code" => {
                Display::Copy(kind, self.expr(cx, &Kind::Text)?, self.ending(cx)?)
            }
            "copy" => {
                let name = self.expr(cx, &Kind::Text)?;
                ensure!(
                    !matches!(self.peek(), "}" | "{" | "->"),
                    "Write what goes on the clipboard after the name, as in `copy \"Copy the list\" list`"
                );
                Display::Clip(name, self.expr(cx, &Kind::Text)?)
            }
            "save" => self.save(cx)?,
            "notify" if !self.own_part(cx, "notify") => {
                self.notifies = true;
                Display::Notify(self.expr(cx, &Kind::Text)?)
            }
            "link" => {
                let label = self.expr(cx, &Kind::Text)?;
                let external = self.eat("external");
                if !external {
                    self.expect("to")?;
                    let here = ["\"/", "\"#"];
                    if !here.iter().any(|start| self.peek().starts_with(start)) {
                        let to = self.address(cx)?;
                        return Ok(Display::Address(label, to, self.ending(cx)?));
                    }
                }
                let path: String =
                    serde_json::from_str(self.plain()?).context("Use a quoted link target")?;
                Display::Link(
                    label,
                    if external {
                        external_link(&path).map_err(|error| {
                            match path.contains(['?', '#', '{']) {
                                true => anyhow::anyhow!(steady(&path)),
                                false => error,
                            }
                        })?
                    } else {
                        site_link(&path)?
                    },
                    self.ending(cx)?,
                )
            }
            "image" => {
                let path = self.site_path()?;
                self.expect("alt")?;
                Display::Image(path, self.expr(cx, &Kind::Text)?)
            }
            "rule" => Display::Rule,
            "evidence" => {
                let (value, ty) = self.infer(cx, 0)?;
                if let Kind::Named(name) = ty
                    && matches!(cx.program.types.get(&name), Some(Definition::Struct(_)))
                {
                    Display::Evidence(name, value)
                } else {
                    bail!("Use a declared struct to select the evidence shared with agents")
                }
            }
            "fact" => {
                let name = self.expr(cx, &Kind::Text)?;
                let value = self.expr(cx, &Kind::Text)?;
                Display::Fact(name, value, self.ending(cx)?)
            }
            "metric" => {
                let name = self.expr(cx, &Kind::Text)?;
                let value = self.expr(cx, &Kind::Int)?;
                let origin = self
                    .eat("at")
                    .then(|| self.expr(cx, &Kind::Revision))
                    .transpose()?;
                match self.measure(cx, false)? {
                    (None, None) => Display::Metric(name, value, origin, self.ending(cx)?),
                    (decimals, unit) => Display::Amount {
                        name,
                        value,
                        origin,
                        decimals,
                        unit,
                        tone: self.ending(cx)?,
                    },
                }
            }
            "bar" => {
                let name = self.expr(cx, &Kind::Text)?;
                self.expect("from")?;
                let from = self.expr(cx, &Kind::Int)?;
                self.expect("to")?;
                let to = self.expr(cx, &Kind::Int)?;
                self.expect("of")?;
                let of = self.expr(cx, &Kind::Int)?;
                let (decimals, unit) = self.measure(cx, true)?;
                Display::Bar {
                    name,
                    from,
                    to,
                    of,
                    unit,
                    tone: self.ending(cx)?,
                    decimals,
                }
            }
            "button" | "form" => {
                let label = self.expr(cx, &Kind::Text)?;
                let (mut detail, mut confirm, mut tone) = (None, None, None);
                let mut primary = false;
                loop {
                    let (word, again) = match self.peek() {
                        "detail" => ("detail", detail.is_some()),
                        "confirm" => ("confirm", confirm.is_some()),
                        "tone" => ("tone", tone.is_some()),
                        "primary" => ("primary", primary),
                        _ => break,
                    };
                    ensure!(!again, "Repeated {word}");
                    match word {
                        "tone" => tone = Some(self.tone(cx)?),
                        "primary" => {
                            self.take()?;
                            ensure!(
                                self.peek() != "if",
                                "A button is always `primary` or never. Write the button in an `if` and in its `else`."
                            );
                            // The button of a form always stands out.
                            primary = kind == "button";
                        }
                        _ => {
                            self.take()?;
                            let text = Some(self.expr(cx, &Kind::Text)?);
                            *(if word == "detail" {
                                &mut detail
                            } else {
                                &mut confirm
                            }) = text;
                        }
                    }
                }
                self.expect("->")?;
                let action = self.name()?;
                self.site(self.pos - 1, Operation::Offer, &action);
                let named = self.pos - 1;
                let Some(def) = cx.program.actions.get(&action) else {
                    self.pos = named;
                    bail!("{}", self.unknown_action(cx.program, &action));
                };
                let (web, agent) = (def.channels.contains("web"), def.channels.contains("agent"));
                ensure!(
                    web || def.proposal && agent,
                    "{}",
                    match (cx.program.uses_layout, agent) {
                        (false, _) => format!("{action} must expose web"),
                        (_, true) => format!(
                            "Only an agent can use {action}. On the page that has to be a `draft`, as in `pub(agent) draft {action}`, and a person approves it. If people do this themselves, write `pub(web) spark {action}`."
                        ),
                        _ => format!(
                            "Nobody can use {action} on a page. Write `web` for that, as in `pub(web, cli) spark {action}`."
                        ),
                    }
                );
                ensure!(
                    !def.workflow,
                    cx.program.wording(
                        "Buttons and forms currently support actions only. Use a view for a waiting workflow.",
                        "Buttons and forms can trigger a spark or a draft. Use a view for a fuse."
                    )
                );
                // The action is the single source of field types. A form may
                // pin some arguments, such as the record that owns the edit.
                let mut fields = vec![];
                let mut defaults = vec![];
                let mut inputs = BTreeMap::new();
                let args = if kind == "form" {
                    ensure!(
                        self.peek() != "(",
                        "Write `-> {action}:` and a line for each value below it, as in `field name \"Name\"` or `bind id = row.id`"
                    );
                    self.expect("{")?;
                    let mut args = vec![];
                    let mut remaining: Scope = def.params.iter().cloned().collect();
                    let depth = self.open.len();
                    while !self.eat("}") {
                        if self.begins(depth) {
                            remaining.remove(self.words[self.pos + 1].1);
                            self.pos = mistakes::end(&self.words, self.pos, false);
                            continue;
                        }
                        let fixed = self.eat("bind");
                        ensure!(fixed || self.eat("field"), self.no_field());
                        let name = self.name()?;
                        let Some(ty) = remaining.remove(&name) else {
                            self.pos -= 1;
                            ensure!(
                                !def.params.iter().any(|(known, _)| *known == name),
                                "{action} has its {name} already"
                            );
                            bail!(
                                "{action} has no `{name}`. It takes {}.",
                                listed(&def.params)
                            );
                        };
                        if fixed {
                            self.expect("=")?;
                            args.push((name, self.expr(cx, &ty)?));
                        } else {
                            let (label, default, input) = self.field(cx, &name, &ty)?;
                            if let Some(default) = default {
                                defaults.push((name.clone(), default));
                            }
                            if let Some(digits) = input.decimals {
                                self.amounts.insert(format!("{action}.{name}"), digits);
                            }
                            if !input.file.is_empty() {
                                self.files.insert(format!("{action}.{name}"));
                            }
                            if !input.plain() {
                                inputs.insert(name.clone(), input);
                            }
                            fields.push((name, ty, label));
                        }
                    }
                    self.open.truncate(depth);
                    if !remaining.is_empty() {
                        let names = def.params.iter().map(|(name, _)| name.as_str());
                        let missing = names.filter(|name| remaining.contains_key(*name));
                        self.pos = named;
                        bail!(
                            "The form for {action} needs a `field` or a `bind` for each of its values. Missing: {}.",
                            missing.collect::<Vec<_>>().join(", ")
                        );
                    }
                    ensure!(
                        !fields.is_empty(),
                        "Use a button for {action} with no editable fields"
                    );
                    args
                } else {
                    self.args(cx, &def.params)
                        .with_context(|| format!("In button for {action}"))?
                };
                Display::Button {
                    label,
                    detail,
                    action,
                    args,
                    fields,
                    defaults,
                    confirm,
                    tone,
                    primary,
                    inputs,
                }
            }
            _ => {
                let qualified = self.qualify(&kind);
                let kind = if cx.program.components.contains_key(&qualified) {
                    qualified
                } else {
                    kind
                };
                let def = cx.program.components.get(&kind).with_context(|| {
                    self.pos = start;
                    if let Some(advice) = self.untoned() {
                        return advice;
                    }
                    if self.later(&["component"], &kind) {
                        return format!(
                            "Unknown element {kind}. It comes further down. Put it above this."
                        );
                    }
                    let components = cx.program.components.keys().map(String::as_str);
                    let near = hints::near(&kind, components);
                    let value = cx.scope.contains_key(&kind) || Builtin::named(&kind).is_some();
                    if matches!(self.within, Within::Table(..)) && value {
                        return columns::BEGIN.into();
                    }
                    if !near.is_empty() {
                        return format!("Unknown element {kind}.{near}");
                    }
                    format!(
                        "Unknown element {kind}. A {} can only read data and offer buttons or forms.{}",
                        cx.program.wording("screen", "page"),
                        if kind.starts_with(|c: char| c.is_ascii_uppercase()) {
                            " Declare a component above the page that shows it.".into()
                        } else {
                            hints::instead(&kind)
                        }
                    )
                })?;
                for table in def.needs.iter().filter_map(|it| it.strip_suffix(".read")) {
                    cx.contract.read(table)?;
                }
                self.site(start, Operation::Render, &kind);
                Display::Use(
                    kind.clone(),
                    self.args(cx, &def.params)
                        .with_context(|| format!("In component {kind}"))?,
                )
            }
        })
    }
}
