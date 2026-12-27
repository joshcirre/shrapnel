//! What people write out of habit from another language, and what to write
//! here. Every word comes from a program that somebody guessed at.
use super::{
    builtins::literal,
    columns::{self, Within},
    expressions::{ContextTypes, Side},
    *,
};

/// Parts that hold others and have no name of their own.
const GROUPS: &[&str] = &[
    "stack", "panel", "notice", "split", "header", "nav", "footer", "tabs",
];

const TYPES: &[(&str, &str)] = &[
    ("String string str text", "Write `Text`."),
    ("Boolean boolean bool", "Write `Bool`."),
    ("Integer integer int i64 i32 number", "Write `Int`."),
    ("Money Decimal Float float Double double Number", WHOLE),
    ("Datetime Timestamp Instant", "Write `DateTime`."),
    ("List Array Set", "Write a list as `Vec<Text>`."),
    (
        "Tally",
        "Give a function the item and the count apart, as in `line(one.item, one.count)`.",
    ),
    (
        "Option Optional Maybe",
        "Write `Text?` for a Text that can be none.",
    ),
    (
        "File Blob Buffer bytes Bytes",
        "Write `Text`. A form gives the text of a file with `field content \"The file\" file csv`.",
    ),
    (
        "Void void Unit None none",
        "Leave out the `->` of a function that gives nothing back, as in `fn pay(id: Int):`.",
    ),
];

const WHOLE: &str =
    "Numbers are whole. Store cents as an Int, and show them with `decimal(cents, 2)`.";
const READS: &str = "`number(text)` reads a whole number that somebody typed, and `read_decimal(text, 2)` an amount such as 12.50, in cents.";
const COUNTS: &str = "`date + 7` counts days and `moment + 90` counts minutes. A difference counts the same way. Months go with `add_months`.";
const LOOPS: &str = "Go through a list or the rows of a table with `for`, or through numbers and days as in `for i in 0 to 6:`. Both ends are part of it.";
const KEEPS: &str = "A page keeps nothing by itself. Use `search`, `tabs` or `details`, or keep the choice in a row of a table.";

const WORDS: &[(&str, &str)] = &[
    ("null nil None undefined", "Write `none`."),
    ("Some", "Write the value itself."),
    ("|", "Write `or`."),
    (
        "or_else unwrap_or unwrap coalesce",
        "Write `due ?? today()` for a value that can be none.",
    ),
    ("&", "Write `and`."),
    ("!", "Write `not`."),
    (
        "?",
        "A `?` only goes after a type. Use `if` to choose between two values, or `due ?? today()` when the first can be none.",
    ),
    ("in", "Write `contains(list, value)`."),
    ("is", "Write `== none` or `!= none`."),
    ("' `", "Put text between double quotes."),
    (";", "A line ends without `;`."),
    (
        ".",
        "Name the row first, as in `let found = tasks.get(id)`, then write `found.name`.",
    ),
    ("#", "A comment starts with `//`."),
    ("while loop until range", LOOPS),
    ("to", "`to` only goes in a loop, as in `for i in 0 to 6:`."),
    (
        "downto down step",
        "`to` only goes up, one by one. Calculate in the loop, as in `let back = 6 - i`.",
    ),
    ("elif elsif elseif", "Write `else if`."),
    (
        "if",
        "An `if` gives no value. Change a `var` in each branch, or return from a function.",
    ),
    ("mod", "Write `%`."),
    ("match switch when case", "Use `if` and `else if`."),
    (
        "throw raise assert panic",
        "Write `require paid else \"Say why not.\"`.",
    ),
    (
        "print println console log",
        "Show it on the page with `text` or `fact`, or write `say \"Saved.\"` in a spark. In a terminal, a `pub(cli) fn` prints what it returns. On a page, `print \"Print it\":` puts a part on paper.",
    ),
    ("alert toast flash", "Write `say \"Saved.\"` in a spark."),
    (
        "emit",
        "Only a spark or a fuse can `emit`. Put a button for that spark here.",
    ),
    (
        "primary",
        "Put it after the label of a button, as in `button \"I took it\" primary -> take(id)`.",
    ),
    (
        "copy clipboard copy_to_clipboard",
        "Write `copy \"Copy the list\" list` on the page.",
    ),
    (
        "upload attach attachment",
        "Write `field content \"The file\" file csv, txt` in a form. The spark gets the text in the file.",
    ),
    (
        "pdf",
        "On the page, `print \"Print it\":` gives paper or a PDF.",
    ),
    (
        "save csv export download to_csv toCsv write_file writeFile write_csv",
        "On the page, write `save \"Save the list\" as \"list.csv\":` with a `table` below it.",
    ),
    (
        "const let var",
        "Write a fixed value as a function, as in `fn limit() -> Int:`.",
    ),
    ("def func function", "Write `fn name(count: Int) -> Int:`."),
    (
        "str string toString to_string",
        "Put the value between braces in a text, as in `\"{count}\"`.",
    ),
    ("int parseInt parse_int", "Write `number(text)`."),
    (
        "round floor ceil",
        "Numbers are whole, and `/` rounds toward zero.",
    ),
    (
        "money currency toFixed",
        "Write `decimal(cents, 2)`, or `metric \"Worth\" cents decimals 2 unit \"€\"`.",
    ),
    ("length size", "Write `len(name)`."),
    ("toLowerCase lowercase", "Write `lower(text)`."),
    ("toUpperCase uppercase", "Write `upper(text)`."),
    ("strip", "Write `trim(text)`."),
    ("includes", "Write `contains(text, part)`."),
    ("startsWith", "Write `starts_with(text, part)`."),
    ("endsWith", "Write `ends_with(text, part)`."),
    (
        "substring substr subList drop dropFirst dropLast",
        "Write `slice(text, 0, 3)` for the first three. It works on a list too.",
    ),
    (
        "charAt char_at chars letters",
        "Write `split(text, \"\")` for a list of its letters.",
    ),
    ("push append", "Write `names += [name]`."),
    (
        "sort order_by orderBy sort_by sortBy sorted_by toSorted reverse reversed",
        "Write `sorted(names)` or `sorted(names, desc)` for a list. Rows get their order in the loop, as in `for task in tasks by due desc`.",
    ),
    (
        "Counter counter frequencies value_counts most_common count_by countBy group_by groupBy distinct unique uniq dedup set",
        "Write `for one in tally(names):`. It gives each different item once, most first, as `one.item` with `one.count`.",
    ),
    (
        "rjust padStart lpad ljust padEnd rpad center zfill",
        "Write `pad_left(text, 10)` or `pad_right(text, 10)` for spaces, and `pad(number, 2)` for 07.",
    ),
    (
        "map filter reduce sum avg average",
        "Go through it with `for`, and add up in a `var`. A table has `tasks.sum(cents)`.",
    ),
    ("add_days days hours minutes", COUNTS),
    (
        "add_seconds addSeconds plusSeconds timedelta",
        "Keep the moment it began, and check `seconds(started, now()) < 30`. `now() + 5` counts minutes.",
    ),
    (
        "second total_seconds",
        "Write `seconds(started, now())` for how many went by, or `format(moment, \"ss\")` for those on the clock.",
    ),
    ("start_of_month", "Write `date(year(due), month(due), 1)`."),
    ("start_of_week", "Write `due - (weekday(due) - 1)`."),
    ("same_month", "Compare `year` and `month`."),
    (
        "Monday Tuesday Wednesday Thursday Friday Saturday Sunday",
        "`weekday(due)` is 1 for Monday and 7 for Sunday.",
    ),
    (
        "limit take top",
        "Write `limit 5` at the end of a `for` over rows, as in `for task in tasks by due limit 5:`. A part of a list is `slice(names, 0, 5)`.",
    ),
    ("input state select textarea", KEEPS),
    (
        "list ul",
        "Use a `for` with a `panel` for each, or with a `row` in a `table`.",
    ),
    (
        "columns th thead tbody tr td cell datatable data_table",
        "Write `table \"What\", \"Price\":`, and below it a `row` with a value for each column.",
    ),
    (
        "div box card column vstack hstack container",
        "Use `panel`, `stack`, `row`, `grid` or `split`.",
    ),
    (
        "a href anchor url mailto tel hyperlink email",
        "Write `link \"Write to them\" to \"mailto:{client.email}\"`.",
    ),
    (
        "h1 h2 h3 p span bold strong",
        "Use `title`, `heading`, `text`, `label` or `caption`.",
    ),
    (
        "confirm detail",
        "Place it before the `->`, as in `button \"Delete\" confirm \"Sure?\" -> remove(id)`.",
    ),
    ("tone", "Place it before the `->` or the `:`."),
    (
        "decimals unit",
        "Place `decimals` and `unit` before `tone`. Only a `metric` and a `bar` have a `unit`.",
    ),
];

/// More words, and names with a dot in them.
const HABITS: &[(&str, &str)] = &[
    (
        "date.today Date.today datetime.today Date LocalDate.now",
        "Write `today()`.",
    ),
    (
        "datetime.now DateTime.now Date.now date.now time.time time.now Instant.now",
        "Write `now()`, or `today()` for the day alone.",
    ),
    (
        "actor user whoami current_user currentUser username get_user getUser current_actor actor.id actor.name user.id user.name current_user.id current_user.name request.user session.user ctx.user context.user auth.user Auth.user auth.id Auth.id",
        "Write `me()`. It is the name of whoever acts, or looks at the page.",
    ),
    ("True TRUE yes", "Write `true`."),
    ("False FALSE no", "Write `false`."),
    ("Number Int", "Write `number(text)`."),
    (
        "parseFloat float Decimal decimal.Decimal parse_float parse_decimal parse_amount parse_money to_cents toCents parse_cents",
        "Write `read_decimal(text, 2)`, which reads 12.50 and 12,50 as 1250. A whole number is `number(text)`.",
    ),
    (
        "parse_csv parseCsv parseCSV csv.reader csv.DictReader csv.parse csv.NewReader CSV.parse Papa.parse pd.read_csv str_getcsv",
        "Write `read_csv(text)`. It gives a list of lines, and each is a list of its cells.",
    ),
    (
        "csv CSV",
        "Write `read_csv(text)` for the lines of a file and their cells. A page gives a file with `save`.",
    ),
    (
        "open file File read_file readFile readFileSync fs.readFile fs.readFileSync File.read Path FileReader load_file loadFile",
        "A program can't reach the disk. A form with `field content \"The file\" file csv` lets somebody choose a file, and the spark gets its text.",
    ),
    (
        "json JSON JSON.parse json.loads json.load json_decode JSON.stringify json.dumps",
        "Nothing reads or writes JSON. Ask for a CSV file, and read it with `read_csv(text)`.",
    ),
    (
        "splitlines read_lines readlines",
        "Write `split(text, \"\\n\")`, or `read_csv(text)` for lines with cells.",
    ),
    (
        "parse_date parseDate to_date toDate strptime fromisoformat Date.parse date.parse date.fromisoformat datetime.strptime DateTime.strptime Date.strptime LocalDate.parse",
        "Write `read_date(text)` for 2026-07-31, or `read_date(text, \"D-M-YYYY\")` for 31-07-2026. It is none for any other text.",
    ),
    (
        "parse_time parseTime to_time Time.parse time.fromisoformat",
        "Write `read_time(text)`, which is none if the text is no time such as 09:30.",
    ),
    (
        "read_moment read_datetime parse_datetime parseDateTime to_datetime datetime.fromisoformat LocalDateTime.parse",
        "Write `datetime(read_date(day) ?? today(), read_time(hour) ?? 00:00)` with the two parts of the text. A text with seconds, as in 09:30:15, is no time.",
    ),
    (
        "String Text",
        "Put the value between braces in a text, as in `\"{count}\"`.",
    ),
    ("len", "Write `len(name)`."),
    (
        "strftime toLocaleDateString toLocaleTimeString toISOString isoformat",
        "Write `format(due, \"D MMM YYYY\")`.",
    ),
    ("Math.max math.max", "Write `max(a, b)`."),
    ("Math.min math.min", "Write `min(a, b)`."),
    ("Math.abs math.abs", "Write `abs(number)`."),
    (
        "Math.random random.randint random.choice random.random",
        "Write `random(1, 6)`. Both ends are part of it.",
    ),
    (
        "return",
        "Only a function can return. Write `break` to leave a `for`, or `continue` for its next round.",
    ),
    ("next", "Write `continue` for the next round of a `for`."),
    ("pass", "Leave out a part that does nothing."),
    (
        "try catch except finally rescue",
        "An action that stops changes nothing, so there is nothing to catch. Check first, with `if` or `require … else`.",
    ),
    ("new", "Leave out `new`."),
    (
        "alert toast flash show_message",
        "Write `say \"Saved.\"` in the action.",
    ),
    (
        "notify notification remind",
        "A `notify` stands on the page, in an `if` or a `for`. Let the action change a row that the page looks at. To tell whoever acts, write `say \"Saved.\"`.",
    ),
    (
        "argv args sys.argv process.argv stdin sys.stdin sys.stdin.read read_stdin readline raw_input",
        "What somebody types after a command or pipes into it is a parameter, as in `pub(cli) fn count(text: Text) -> Int:`.",
    ),
    ("^", "There are no powers. Multiply, as in `side * side`."),
];

/// What people begin with for something that is used without a page.
const CALLS: &[(&str, &str)] = &[
    (
        "command cmd cli main script tool",
        "Write `pub(cli) spark start(project: Text):` for what somebody does in a terminal, and `pub(cli) fn` for what they ask there.",
    ),
    (
        "endpoint route api http webhook hook post get put server handler listen device",
        "Write `pub(http) spark check(code: Text) -> Bool:` for what a device or a script does, and `pub(http) fn` for what it asks.",
    ),
];

/// Words that belong where a table or a field is declared. Elsewhere they are
/// names like any other.
const DECLARED: &[(&str, &str)] = &[
    (
        "class type record interface data dataclass model entity schema",
        "Write `struct Size:` for a value with fields, or `table things:` for rows to keep.",
    ),
    (
        "use include using from require",
        "Write `import helpers` for the file `helpers.shr` next to this one.",
    ),
    (
        "primary key autoincrement serial",
        "Begin a table with `id: Int`. New rows get their number by themselves.",
    ),
    (
        "not nullable optional",
        "A column always has a value, unless its type ends in `?`, as in `due: Date?`.",
    ),
    (
        "unique",
        "Check it in the action, as in `require tasks.count(name: name) == 0 else \"There is one already.\"`.",
    ),
];

/// What gives a name its type in front, in languages that do that.
const FIRST: &str = "const final auto local mut int Int Integer integer str Str String string Text bool Bool Boolean boolean float Float double Double Decimal Money Date DateTime Time";

/// Values that another language has a word for.
const VALUES: &str = "actor current_user currentUser whoami null nil None undefined True TRUE yes False FALSE no argv args stdin Monday Tuesday Wednesday Thursday Friday Saturday Sunday";

pub(super) const ONLY_A_NAME: &str = "`me()` is only the name, a Text. What else you know about people is in a table of yours, so look there with `people.find(name: me())`.";

/// What can come after a value on the same line.
const FOLLOWS: &[&str] = &[
    "and", "or", "else", "tone", "at", "decimals", "unit", "of", "to", "detail", "confirm", "show",
    "by", "limit", "desc", "primary", "suggest",
];

pub(super) const NEEDS: &str = "There is one `needs`, before `fails`, with a comma between what is in it, as in `needs loans.write, friends.write`.";

const LISTS: &str = "append push add map filter reduce forEach each";

const ABSENT: &str = "Check first that it is there, as in `if due != none:`. Or say what to use when it isn't, as in `due ?? today()`.";

const BELOW: &str = "Declare a function above the first place that uses it. It can't use itself.";

const ALONE: &str = "A text can't stand on its own. On a page, begin the line with `text`, `heading` or `fact`. A remark goes after `//`.";

/// Whether this word goes on with a value instead of beginning the next one.
pub(super) fn follows(word: &str) -> bool {
    FOLLOWS.contains(&word) || matches!(word, "in" | "is" | "mod" | "where" | "if" | "for")
}

fn advice(word: &str) -> Option<&'static str> {
    find(WORDS, word).or_else(|| find(HABITS, word))
}

/// What to write here for a word of another language, for `frag docs`.
#[cfg(feature = "native")]
pub fn habit(word: &str) -> Option<&'static str> {
    advice(word)
        .or_else(|| find(DECLARED, word))
        .or_else(|| find(TYPES, word))
}

fn find(words: &'static [(&str, &str)], word: &str) -> Option<&'static str> {
    let known = |entry: &&(&str, &str)| entry.0.split(' ').any(|known| known == word);
    words.iter().find(known).map(|entry| entry.1)
}

/// How many letters are different, swapped, missing or too much.
fn distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (a, b): (Vec<_>, Vec<_>) = (a.chars().collect(), b.chars().collect());
    let mut rows = [vec![], (0..=b.len()).collect::<Vec<_>>()];
    for (i, letter) in a.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, other) in b.iter().enumerate() {
            let other_letter = usize::from(letter != other);
            let mut least = (rows[1][j] + other_letter)
                .min(rows[1][j + 1] + 1)
                .min(row[j] + 1);
            if i > 0 && j > 0 && a[i - 1] == *other && *letter == b[j - 1] {
                least = least.min(rows[0][j - 1] + 1);
            }
            row.push(least);
        }
        rows = [std::mem::take(&mut rows[1]), row];
    }
    rows[1][b.len()]
}

/// The name that somebody probably meant, after a space.
pub(super) fn near<'n>(name: &str, known: impl IntoIterator<Item = &'n str>) -> String {
    let likely = |other: &'n str| {
        let short = name.len().min(other.len());
        let far = distance(name, other);
        let begins = other.starts_with(name) || name.starts_with(other);
        (far <= short / 2 && far <= 1.max(short / 4) || begins && short > 2).then_some((far, other))
    };
    let known = known.into_iter().filter(|other| *other != name);
    let known = known.filter_map(likely);
    known
        .min_by_key(|(far, _)| *far)
        .map_or_else(String::new, |(_, other)| {
            format!(" Did you mean `{other}`?")
        })
}

/// The one of these that somebody probably meant, or else all of them.
pub(super) fn choose<'n>(name: &str, known: impl Iterator<Item = &'n str> + Clone) -> String {
    let near = near(name, known.clone());
    if near.is_empty() {
        let all: Vec<_> = known.collect();
        return format!(" It has {}.", all.join(", "));
    }
    near
}

/// What to write instead of a word that begins no declaration, or nothing if
/// it does begin one.
pub(super) fn undeclared(word: &str) -> Option<String> {
    let known = "page component fn pub table struct enum drill signal wire view import open screen effect layer provide expose browser scenario example module";
    let known: Vec<_> = known.split(' ').collect();
    if known.contains(&word) {
        return None;
    }
    if let Some(advice) = find(CALLS, word) {
        return Some(format!(" {advice}"));
    }
    Some(match instead(word) {
        _ if word == "export" => {
            " Say who can do it, as in `pub(web) spark add(name: Text):`. A `fn` and a table need nothing in front.".into()
        }
        advice if advice.is_empty() => near(word, known),
        advice => advice,
    })
}

/// What to write instead of this word, after a space.
pub(super) fn instead(word: &str) -> String {
    advice(word).map_or_else(String::new, |advice| format!(" {advice}"))
}

/// What to write instead of `12.50`, `0..7` or `7.days`.
pub(super) fn after_number(next: &str) -> &'static str {
    match next {
        "." => LOOPS,
        _ if next.starts_with(|c: char| c.is_ascii_digit()) => WHOLE,
        _ => COUNTS,
    }
}

/// Why this is no row of that table, where one belongs.
pub(super) fn no_row(cx: &ContextTypes<'_>, table: &str, name: &str) -> String {
    let wanted = format!("This takes a row of {table}");
    match cx.table(name) {
        Some(other) if other != table => format!("{wanted}, and {name} is one of {other}."),
        Some(_) => format!("{wanted}, so write only `{name}`."),
        None => format!(
            "{wanted} by its name. That is one from `for found in {table}:`, or from `let found = {table}.get(id)`."
        ),
    }
}

/// An `insert` without these columns. They are in the order of the table.
/// `named` is whether it names any other.
pub(super) fn left_out(
    cx: &ContextTypes<'_>,
    table: &str,
    missing: &[&(String, Kind)],
    named: bool,
) -> String {
    let names: Vec<_> = missing
        .iter()
        .map(|(name, kind)| format!("{name}: {kind:?}"))
        .collect();
    let said = format!("`{table}.insert` leaves out {}.", names.join(", "));
    if !named {
        return format!("{said} Name each column, as in `{}: …`.", missing[0].0);
    }
    let fixed = missing.iter().filter_map(|(name, kind)| {
        let mut tables = cx.program.tables.keys();
        let value = match kind {
            // It can be the ID of a row, and then no number is right for all.
            Kind::Int if tables.any(|table| table.starts_with(name.as_str())) => None,
            Kind::Date | Kind::Time | Kind::DateTime => None,
            Kind::Vector(_) => Some("[]".to_owned()),
            _ => cx.some(kind),
        }?;
        let column = format!("{name}: {kind:?} = {value}");
        Some((*kind == Kind::Text, column))
    });
    let advice = match fixed.min_by_key(|(text, _)| *text) {
        Some((_, column)) => format!(
            "If one is nearly always the same, give it a default in the table, as in `{column}`."
        ),
        None => format!(
            "If one isn't always known, let it be none in the table, as in `{}?`.",
            names[0]
        ),
    };
    format!("{said} {advice}")
}

/// Where to say that something is changed here.
pub(super) fn undeclared_need(p: &Program, needs: &Names, need: &str) -> String {
    let known = needs.iter().map(String::as_str);
    let all: Vec<_> = known.chain([need]).collect();
    format!(
        "{} `needs {}`.",
        p.wording(
            "Put what it can change before its `{`:",
            "The first line under its name says what it can change:"
        ),
        all.join(", ")
    )
}

/// Why this can't go after `needs`.
pub(super) fn unknown_need(p: &Program, asks: &super::fuses::Asks, name: &str) -> String {
    // What a fuse waits for is a table, `assign.approve`.
    let table = name.strip_suffix(".write").unwrap_or(name);
    if let Some((fuse, question)) = table.split_once('.')
        && asks.get(fuse).is_some_and(|it| it.contains_key(question))
    {
        return match p.tables.contains_key(table) {
            true => format!(
                "Write `{table}.write` to take a question back. What only reads them needs nothing here."
            ),
            false => format!("`{table}` comes from the fuse {fuse}, so put this below that one."),
        };
    }
    let (root, kind) = match name.split_once('.') {
        Some((root, _)) => (root, "capability"),
        None => (name, "layer"),
    };
    if p.tables.contains_key(root) {
        return format!(
            "Write `{root}.write` to change rows. What only reads them needs nothing here."
        );
    }
    let tables = p.tables.keys().chain(p.layers.keys());
    let advice = match near(root, tables.map(String::as_str)) {
        advice if advice.is_empty() => near(name, p.effects.keys().map(String::as_str)),
        advice => advice,
    };
    let stop = if advice.is_empty() { "" } else { "." };
    format!("Unknown {kind} {name}{stop}{advice}")
}

pub(super) fn unknown_type(p: &Program, name: &str) -> String {
    if p.tables.contains_key(name) {
        return format!(
            "{name} is a table. Only a function and a component take one of its rows. Keep the ID of the row here, which is an Int, and read it with `{name}.get(id)`."
        );
    }
    let advice = find(TYPES, name).map_or_else(String::new, |advice| format!(". {advice}"));
    format!("Unknown type {name}{advice}")
}

/// Why one type doesn't go where the other is expected.
pub(super) fn mismatch(p: &Program, expected: &Kind, (value, got): Side<'_>) -> String {
    let advice = match (expected.inner(), got.inner()) {
        (Kind::Bool, _) if got.optional() => ". Ask whether it is there with `!= none`.".into(),
        (Kind::Text, Kind::Vector(_) | Kind::Nothing) => String::new(),
        (Kind::Text, _) => ". Put it between braces, as in `\"{count}\"`.".into(),
        (Kind::Int, Kind::Text) => {
            format!(". Leave out the braces and `decimal`. {READS}")
        }
        (Kind::Date, Kind::DateTime) => ". Write `date(moment)`.".into(),
        (Kind::Date, Kind::Int) => subtracts(value).unwrap_or_else(|| format!(". {A_DATE}")),
        (expected, Kind::Text) => unquoted(p, expected, value),
        _ => String::new(),
    };
    format!("Expected {expected:?}, got {got:?}{advice}")
}

/// What to write for `2026-07-31` in a program that has no dates yet. It can be
/// from before there were any.
pub(super) fn subtracts(value: &Expr) -> Option<String> {
    let Expr::Binary(start, _, day) = value else {
        return None;
    };
    let Expr::Binary(year, _, month) = &**start else {
        return None;
    };
    let parts = [year, month, day].map(|part| match &**part {
        Expr::Value(Value::Number(part)) => part.as_i64(),
        _ => None,
    });
    let [Some(year @ 1000..), Some(month), Some(day)] = parts else {
        return None;
    };
    Some(format!(
        ". This program has no `Date` or `today()`, so `{year}-{month:02}-{day:02}` is a subtraction here. Write `date({year}, {month}, {day})`."
    ))
}

const A_DATE: &str = "Write a date as 2026-07-31, without quotes.";

/// What to write for a value of this type, where somebody has a text.
fn unquoted(p: &Program, kind: &Kind, text: &Expr) -> String {
    match kind {
        _ if literal(text) == Some("") => ". Write `none` for what isn't there.".into(),
        Kind::Int if literal(text).is_some() => ". Write a number without quotes.".into(),
        Kind::Int => format!(". {READS}"),
        Kind::Date if literal(text).is_some() => format!(". {A_DATE}"),
        Kind::Date => ". `read_date(text)` reads one that somebody typed.".into(),
        Kind::Time if literal(text).is_none() => {
            ". `read_time(text)` reads one that somebody typed.".into()
        }
        Kind::Time => ". Write a time as 09:30, without quotes.".into(),
        Kind::DateTime => ". Write a moment as 2026-07-31T09:30, without quotes.".into(),
        Kind::Named(name) => {
            let known = p.variants.get(name).map_or(&[][..], Vec::as_slice);
            let said = literal(text).unwrap_or_default();
            let words = p.names.get(name);
            let meant = known.iter().find(|known| {
                let named = words.and_then(|words| words.get(*known));
                known.eq_ignore_ascii_case(said) || named.is_some_and(|named| named == said)
            });
            let some = meant.or(known.first());
            some.map_or_else(String::new, |some| format!(". Write `{name}.{some}`."))
        }
        _ => String::new(),
    }
}

/// Why two values don't go together.
pub(super) fn apart(p: &Program, op: &str, left: Side<'_>, right: Side<'_>) -> String {
    let (a, b) = (left.1, right.1);
    let advice = match (a.inner(), b.inner()) {
        (Kind::Date, Kind::DateTime) | (Kind::DateTime, Kind::Date) => {
            ". Take the day of a moment with `date(moment)`.".into()
        }
        (Kind::Date, Kind::Time) => ". Write `datetime(date, time)`.".into(),
        (Kind::Text, Kind::Int | Kind::Date) | (Kind::Int | Kind::Date, Kind::Text)
            if op == "+" =>
        {
            ". Put it between braces, as in `\"{count}\"`.".into()
        }
        (Kind::Date, Kind::Int) => subtracts(right.0).unwrap_or_default(),
        (Kind::Text, Kind::Int) if op == "*" => {
            ". Write `repeat(text, 3)` for the same text three times.".into()
        }
        (kind, Kind::Text) if op != "+" => unquoted(p, kind, right.0),
        (Kind::Text, kind) if op != "+" => unquoted(p, kind, left.0),
        _ => String::new(),
    };
    format!("Cannot combine {a:?} and {b:?}{advice}")
}

impl ContextTypes<'_> {
    /// What is wrong with a name that isn't there.
    pub(super) fn unknown(&self, key: &str, called: bool, alone: bool) -> String {
        let named = alone && !VALUES.split(' ').any(|value| value == key);
        if let Some(advice) = self.dotted(key).filter(|_| !named) {
            return format!("Unknown value {key}. {advice}");
        }
        if let Some((whole, part)) = key.rsplit_once('.')
            && let Ok(kind) = self.resolve(whole)
            && let Some(fields) = self.parts(kind.inner())
        {
            if kind.optional() {
                return self.maybe(&Expr::Ref(whole.into()));
            }
            let names = fields.iter().map(|(name, _)| name.as_str());
            let advice = choose(part, names);
            return format!("Unknown value {key}. {kind:?} has no `{part}`.{advice}");
        }
        if let Some((whole, "name" | "label" | "title" | "text" | "value")) = key.rsplit_once('.')
            && let Ok(kind) = self.resolve(whole)
            && let Kind::Named(_) = kind.inner()
        {
            return format!(
                "Unknown value {key}. Write `\"{{{whole}}}\"` for its words. The enum can say what those are, as in `enum Kind {{ DvdBox \"DVD box\" }}`."
            );
        }
        let (root, part) = key.split_once('.').unwrap_or((key, ""));
        let last = key.rsplit('.').next().unwrap_or(key);
        let is = |name: &str| self.scope.contains_key(name);
        let row = |name: &str| is(&qualified(name, "$revision"));
        let p = self.program;
        let around = || {
            let names = self.scope.keys().chain(p.tables.keys());
            names.filter_map(|name| name.split('.').next())
        };
        // A wrong name in front says more than what comes after it, and a row
        // has no more than its columns.
        let column = row(root) && !part.contains('.');
        let there = is(root) || row(root) || near(root, around()).is_empty();
        let fits = !named && (part.is_empty() || there && !column);
        let advice = if p.tables.contains_key(root) && !is(root) {
            match part {
                "" => format!(
                    " {root} is a table. Count its rows with `{root}.count()`, or go through them with `for`."
                ),
                "get" => format!(" Name the row first, as in `let found = {root}.get(id)`."),
                "count" => format!(" Write `{root}.count()`."),
                "first" | "find_first" | "find_one" | "findOne" | "find_by" | "first_where" => {
                    format!(" `{root}.find(…)` gives the ID of the first row that fits, or none.")
                }
                "insert" => format!(" Name the new ID first, as in `let id = {root}.insert(…)`."),
                "add" | "create" | "push" | "append" => {
                    format!(" Write `let id = {root}.insert(…)`.")
                }
                "update" | "delete" => {
                    format!(
                        " `{root}.{part}(…)` gives nothing back, so it needs a line of its own."
                    )
                }
                _ => format!(
                    " A table has `get`, `find`, `count`, `sum`, `min` and `max`. Go through some of its rows with `for found in {root} where … by … limit 5`."
                ),
            }
        } else if root == "me" && !part.is_empty() && !is(root) && !row(root) {
            format!(" {ONLY_A_NAME}")
        } else if row(key) {
            format!(" {key} is a row. Name one of its columns, as in `{key}.id`.")
        } else if part.is_empty()
            && let Some(column) = self.scope.keys().find(|name| {
                name.split_once('.')
                    .is_some_and(|(of, name)| name == key && row(of))
            })
        {
            format!(" Name its row too, as in `{column}`.")
        } else if let Some((name, _)) = p
            .variants
            .iter()
            .find(|(_, values)| part.is_empty() && values.iter().any(|value| value == key))
        {
            format!(" Write `{name}.{key}`.")
        } else if let Some(values) = p.variants.get(key) {
            let all: Vec<_> = values
                .iter()
                .map(|value| format!("{key}.{value}"))
                .collect();
            format!(
                " Write `{}`, or go through a list, as in `for one in [{}]:`.",
                all[0],
                all.join(", ")
            )
        } else if called && matches!(p.types.get(key), Some(Definition::Struct(_))) {
            format!(" {key} is a struct. Write `{key} {{ … }}`.")
        } else if !called && Builtin::named(key).is_some() {
            format!(" Write `{key}()`.")
        } else if !called && let Some(function) = p.functions.get(key) {
            let args = if function.params.is_empty() {
                ""
            } else {
                "…"
            };
            format!(" Write `{key}({args})`.")
        } else if let Some(advice) = advice(last).filter(|_| fits) {
            format!(" {advice}")
        } else if called && !part.contains('.') && !is(root) && !row(root) {
            let own = p.functions.keys().map(String::as_str);
            let near = match part {
                "" => near(key, own.chain(Builtin::names())),
                _ => near(root, around()),
            };
            if near.is_empty() {
                format!(" {BELOW}")
            } else {
                near
            }
        } else if let Some((name, _)) = key.rsplit_once('.')
            && let Some(kind) = self.scope.get(name)
        {
            format!(" {name} is {kind:?}.")
        } else if row(root) {
            let columns = self.scope.keys().filter_map(|name| name.split_once('.'));
            let columns = columns.filter(|(of, column)| *of == root && !column.contains('$'));
            let mut columns: Vec<_> = columns.map(|(_, column)| column).collect();
            columns.sort_unstable();
            let columns = choose(part, columns.into_iter());
            format!(" {root} has no column {part}.{columns}")
        } else {
            let fixed = ["true", "false", "none"].into_iter();
            near(root, around().chain(fixed.filter(|_| !called)))
        };
        let stop = if advice.is_empty() { "" } else { "." };
        format!("Unknown value {key}{stop}{advice}")
    }
}

impl Parser<'_> {
    /// What to write for `at + next - first` with two dates, which adds the
    /// first one before anything is taken away. `start` is where it begins, and
    /// the parser is at the `+`.
    pub(super) fn grouped(
        &mut self,
        cx: &ContextTypes,
        start: usize,
        (kind, other): (&Kind, &Kind),
        end: usize,
    ) -> Option<String> {
        let sign = self.pos;
        let fits = other.dated() && (kind == &Kind::Int || kind == other);
        if !fits || self.peek() != "+" || self.words[end].1 != "-" {
            return None;
        }
        self.pos = end + 1;
        let last = self.infer(cx, 7);
        let (end, from) = (std::mem::replace(&mut self.pos, sign), self.words[start]);
        let (line, word, column) = self.words[end - 1];
        if line != from.0 || !last.is_ok_and(|(_, kind)| &kind == other) {
            return None;
        }
        let line = self.lines[line - 1];
        let (before, after) = (from.2 - 1, self.words[sign + 1].2 - 1);
        Some(format!(
            ". Put brackets around the difference, as in `{}({})`.",
            &line[before..after],
            &line[after..column - 1 + word.len()]
        ))
    }

    /// Whether the program declares this further down.
    pub(super) fn later(&self, kinds: &[&str], name: &str) -> bool {
        let mut rest = self.words[self.pos..].windows(2);
        rest.any(|words| kinds.contains(&words[0].1) && words[1].1 == name)
    }

    /// What is wrong with a name that isn't there. The program's own function
    /// can have a name that another language has for something else.
    pub(super) fn unknown(&self, cx: &ContextTypes, key: &str, called: bool) -> String {
        if called && self.comes(&["fn"], key) {
            return format!("Unknown value {key}. {BELOW}");
        }
        let word = |at: usize| self.words.get(self.pos + at).map_or("", |word| word.1);
        let before = self.pos.checked_sub(1).map_or("", |at| self.words[at].1);
        let there = matches!(word(1), "==" | "!=") && word(2) == "none"
            || matches!(before, "if" | "not") && word(1) == "{";
        if there && cx.scope.contains_key(&qualified(key, "$revision")) {
            return format!(
                "Unknown value {key}. {key} is a row, and `get` stops when there is none. Ask first, as in `if tasks.count(id: id) > 0:`."
            );
        }
        if word(1) == "[" && cx.program.tables.contains_key(key) {
            return format!("Unknown value {key}. Write `{key}.get(id)`.");
        }
        // With nothing of its own after it, it is the name of a value. Then it
        // says nothing about a part of a page or a function with that name.
        let after = self.words.get(self.pos + 1);
        let after = after.filter(|after| after.0 == self.words[self.pos].0);
        let more = after.is_some_and(|(_, after, _)| {
            after.starts_with('"') || identifier_token(after) && !FOLLOWS.contains(after)
        });
        cx.unknown(key, called, !called && !more && !key.contains('.'))
    }

    /// Whether this is declared further down, or is what is being read.
    fn comes(&self, kinds: &[&str], name: &str) -> bool {
        if self.inside.is_some() {
            // Only the words between the braces are at hand. What is above is
            // known already, so anywhere in the source will do.
            let mut words = vec![];
            for (at, line) in self.lines.iter().enumerate() {
                let _ = lex(&mut words, at + 1, line, 0);
            }
            let mut pairs = words.windows(2);
            return pairs.any(|words| kinds.contains(&words[0].1) && words[1].1 == name);
        }
        let mut above = self.words[..self.pos].windows(2).rev();
        let inside = above.find(|words| kinds.contains(&words[0].1));
        inside.is_some_and(|words| words[1].1 == name) || self.later(kinds, name)
    }

    /// Why nobody can do this.
    pub(super) fn unknown_action(&self, p: &Program, name: &str) -> String {
        let names: Vec<_> = p.actions.keys().map(String::as_str).collect();
        let near = near(name, names.iter().copied());
        let advice = match names.as_slice() {
            _ if self.later(&["action", "proposal", "workflow"], name) => {
                " It comes further down. Put it above this.".into()
            }
            _ if !near.is_empty() => near,
            _ if !instead(name).is_empty() => instead(name),
            [] => format!(" Declare it above this, as in `pub(web) spark {name}(id: Int):`."),
            names => format!(" There is {}.", names.join(", ")),
        };
        format!("Unknown action {name}.{advice}")
    }

    /// A `tone` after a part that never has one.
    pub(super) fn untoned(&self) -> Option<String> {
        let (line, word, _) = self.words[self.pos];
        let before = self.words[..self.pos].iter().rev();
        let before = before.take_while(|word| word.0 == line && word.1 != "}");
        let first = before.last()?.1;
        let plain = ["tabs", "tab", "details", "search", "print", "copy", "rule"];
        (word == "tone" && plain.contains(&first)).then(|| {
            format!("`{first}` has no tone. A `text`, a `panel` and a `button` can have one.")
        })
    }

    /// A word on the line before its `:`, where nothing more can be.
    pub(super) fn stray(&self, p: &Program) -> Option<String> {
        let (line, word, _) = self.words[self.pos];
        // The braces that close the blocks above it are on this line too.
        let before = self.words[..self.pos].iter().rev();
        let before = before.take_while(|word| word.0 == line && word.1 != "}");
        let before: Vec<_> = before.map(|word| word.1).collect();
        let first = *before.last()?;
        if let Some(advice) = self.untoned() {
            return Some(advice);
        }
        if first == "needs" && (word == "and" || identifier_token(word)) {
            return Some(NEEDS.into());
        }
        if word.starts_with('"') && GROUPS.contains(&first) {
            return Some(format!(
                "`{first}:` has no name. Put a `heading` in it or above it."
            ));
        }
        let known: &[&str] = match first {
            _ if word != "->" && !identifier_token(word) => return None,
            "for" => &["where", "by", "desc", "limit", "and", "or"],
            "if" | "else" => &["and", "or"],
            _ => &["tone"],
        };
        let near = near(word, known.iter().copied().filter(|known| *known != word));
        let rows = matches!(before[..], [table, "in", ..] if p.tables.contains_key(table));
        let advice = match instead(word) {
            advice if !advice.is_empty() && !["filter", "when"].contains(&word) => advice,
            _ if !near.is_empty() || word == "desc" => near,
            advice if rows || first == "for" && !advice.is_empty() => {
                " Choose rows with `where`, as in `for task in tasks where …:`.".into()
            }
            _ if before.contains(&"by") && !before.contains(&"limit") => {
                " Put a comma between two columns, as in `by due desc, name`.".into()
            }
            advice => advice,
        };
        Some(match advice.is_empty() {
            true => format!("`{word}` doesn't go here. The line is complete without it."),
            false => format!("`{word}` doesn't go here.{advice}"),
        })
    }

    /// A statement that isn't one.
    pub(super) fn unknown_statement(&self, cx: &ContextTypes) -> String {
        let word = self.peek();
        let part = self.words.get(self.pos + 2).map_or("", |word| word.1);
        if word == "." {
            return instead(word).trim_start().into();
        }
        let p = cx.program;
        let here = self.words[self.pos..].iter();
        let mut here = here.take_while(|word| word.0 == self.words[self.pos].0);
        let row = cx.scope.contains_key(&qualified(word, "$revision"));
        let habit = advice(part).filter(|_| self.next_is("."));
        let value = cx.contract.returns.is_some()
            && (cx.scope.contains_key(word) || row)
            && habit.is_none()
            && !here.any(|word| matches!(word.1, "=" | "+=" | "-="));
        let action = ["action", "proposal", "workflow"];
        let advice = if p.actions.contains_key(word)
            || self.next_is("(") && self.comes(&action, word)
        {
            " One action can't start another. Put what they share in a `fn`, which can change tables too.".into()
        } else if value {
            " Write `return` in front of what the function gives back.".into()
        } else if self.next_is("(")
            && (p.functions.contains_key(word) || Builtin::named(word).is_some())
        {
            format!(" Keep what it gives back, as in `let result = {word}(…)`.")
        } else if self.next_is("(") && self.comes(&["fn"], word) {
            format!(" {BELOW}")
        } else if row {
            " Change a row with `table.update(id, column: value)`.".into()
        } else if matches!(cx.scope.get(word), Some(Kind::Vector(_))) && self.next_is("[") {
            format!(
                " An item of a list can't change by itself. Make another list with a `for`, and add to it as in `{word} += [item]`."
            )
        } else if let Some(Kind::Named(kind)) = cx.scope.get(word)
            && self.next_is(".")
        {
            format!(
                " One part of {word} can't change by itself. Write all of it, as in `{word} = {kind} {{ … }}` for a `var`."
            )
        } else if cx.scope.contains_key(word) {
            match habit {
                Some(advice) => format!(" {advice}"),
                None => format!(" Write `{word} += 1` or `{word} = {word} * 2`."),
            }
        } else if self.next_is(".") && find(WORDS, word).is_none() {
            near(word, p.tables.keys().map(String::as_str))
        } else if matches!(word, "text" | "title" | "heading" | "caption") {
            format!(
                " `{word}` goes on a page. Write `say \"Saved.\"` to tell somebody what they just did."
            )
        } else if self.next_is("(") && instead(word).is_empty() {
            format!(" {BELOW}")
        } else {
            instead(word)
        };
        let stop = if advice.is_empty() { "" } else { "." };
        format!("Unknown statement or table `{word}`{stop}{advice}")
    }
}

impl ContextTypes<'_> {
    /// `date.today`, `tasks.length` and `due.year`, which are functions here.
    fn dotted(&self, key: &str) -> Option<String> {
        if let Some(advice) = find(HABITS, key) {
            return Some(advice.into());
        }
        let (root, part) = key.rsplit_once('.')?;
        match (self.scope.get(root), part) {
            (Some(kind), _) if kind.inner().dated() => {
                Builtin::named(part).map(|_| format!("Write `{part}({root})`."))
            }
            (None, _) if !self.program.tables.contains_key(root) => None,
            (None, "length" | "len" | "size") => Some(format!("Write `{root}.count()`.")),
            (None, "by_id" | "find_by_id" | "findById" | "fetch") => {
                Some(format!("Write `let found = {root}.get(id)`."))
            }
            (None, "find" | "find_by" | "findBy" | "find_one" | "findOne" | "lookup") => {
                Some(format!(
                    "`{root}.get(id)` is the row with this ID. `{root}.find(name: …)` gives the ID of the first row that fits, or none."
                ))
            }
            _ => None,
        }
    }
}

/// The words on one line of a program that could not be read.
struct Line<'a, 'b> {
    parser: &'a Parser<'b>,
    from: usize,
    until: usize,
}

impl Line<'_, '_> {
    fn word(&self, at: usize) -> &str {
        match (self.from..self.until).contains(&at) {
            true => self.parser.words[at].1,
            false => "",
        }
    }

    /// Without a space between this word and the next.
    fn touches(&self, at: usize) -> bool {
        let (_, word, column) = self.parser.words[at];
        at + 1 < self.until && self.parser.words[at + 1].2 == column + word.len()
    }

    /// The first place with this word, before the block that the line opens.
    fn head(&self, word: &str) -> Option<usize> {
        let mut head = (self.from..self.until).take_while(|at| self.word(*at) != "{");
        head.find(|at| self.word(*at) == word)
    }

    /// What somebody wrote as another language has it, and where. None of this
    /// can be in a program that compiles.
    fn habit(&self) -> Option<(usize, String)> {
        let start = self.word(self.from);
        let named = |at: usize| identifier_token(self.word(at));
        if FIRST.split(' ').any(|word| word == start)
            && named(self.from + 1)
            && self.word(self.from + 2) == "="
        {
            let name = self.word(self.from + 1);
            let advice = if self.parser.words[self.from].2 == 1 {
                let name = name.to_lowercase();
                format!("Write a fixed value as a function, as in `fn {name}() -> Int:`.")
            } else {
                format!("Write `let {name} = …`, or `var {name} = …` if it changes later.")
            };
            return Some((self.from, advice));
        }
        if start == "enum" {
            let at = (self.from..self.until).find(|at| ["=", "|"].contains(&self.word(*at)))?;
            if self.word(at + 1).starts_with('"') {
                let advice = "Write the name right after the value, as in `enum Kind { DvdBox \"DVD box\" }`.";
                return Some((at, advice.into()));
            }
            let advice =
                "The values of an enum are names with commas, as in `enum Kind { Tool, Book }`.";
            return Some((at, advice.into()));
        }
        if start == "for" {
            let row = |rest: &str| {
                let (name, table) = (self.word(self.from + 1), self.word(self.from + 3));
                format!("Write `for {name} in {table} {rest}:`.")
            };
            if self.word(self.from + 1) == "(" {
                let advice = "Leave out the brackets, as in `for task in tasks:`.";
                return Some((self.from + 1, advice.into()));
            }
            if let Some(at) = self.head("if") {
                return Some((at, row("where …")));
            }
        }
        let tests = ["if", "elif", "for", "require"].contains(&start)
            || start == "else" && self.word(self.from + 1) == "if";
        if tests && let Some(at) = self.head("=") {
            let sign = match self.word(at - 1) {
                "!=" => "!=",
                _ => "==",
            };
            return Some((at, format!("Compare with `{sign}`.")));
        }
        (self.from..self.until).find_map(|at| Some((at, self.sign(at)?)))
    }

    fn alone(&self) -> Option<(usize, String)> {
        let text = self.from == self.parser.pos && self.word(self.from).starts_with('"');
        let advice = match self.parser.within {
            Within::Table(..) => columns::BEGIN,
            _ => ALONE,
        };
        text.then(|| (self.from, advice.into()))
    }

    /// `Int count`, `count Int`, or one of them alone, where both belong.
    fn typed(&self) -> Option<(usize, String)> {
        let at = self.parser.pos.checked_sub(1)?;
        let (name, kind) = (self.word(at), self.word(at + 1));
        let capital = |word: &str| word.starts_with(|c: char| c.is_ascii_uppercase());
        if let Some(advice) = find(DECLARED, name) {
            return Some((at, advice.into()));
        }
        let advice = match (capital(name), kind) {
            (true, _) if identifier_token(kind) => format!("Write `{kind}: {name}`."),
            (false, _) if capital(kind) => format!("Write `{name}: {kind}`."),
            (false, ")" | ",") => format!("Write `{name}: …` with a colon."),
            _ => return None,
        };
        Some((at, advice))
    }

    fn sign(&self, at: usize) -> Option<String> {
        let (word, next, close) = (self.word(at), self.word(at + 1), self.touches(at));
        let before = self.word(at.wrapping_sub(1));
        let after_name = identifier_token(before) && self.touches(at - 1);
        let within = |end: &str, word: &str| {
            let mut inside = (at + 1..self.until).take_while(|at| self.word(*at) != end);
            inside.any(|at| self.word(at) == word)
        };
        let advice = match (word, next) {
            ("==" | "!=", "=") if close => format!("Write `{word}`."),
            ("<", ">") if close => "Write `!=`.".into(),
            ("-", "-") if at == self.from && !self.touches(at + 1) => find(WORDS, "#")?.into(),
            ("+", "+") | ("-", "-") if close => {
                let name = if after_name { before } else { self.word(at + 2) };
                format!("Write `{name} {word}= 1`.")
            }
            ("*", "*") if close => find(HABITS, "^")?.into(),
            ("?", ".") if close => ABSENT.into(),
            ("!", _) if after_name => ABSENT.into(),
            ("f" | "F" | "$", text) if close && text.starts_with('"') => {
                format!("A text takes values by itself. Leave out the `{word}`, as in `\"Hi {{name}}\"`.")
            }
            ("order" | "sort" | "sorted", "by") => {
                format!("Leave out `{word}`, as in `for task in tasks where … by …:`. After `by` comes a column, then `desc` if the highest goes first.")
            }
            ("new", "Date") => "Write `today()` or `now()`.".into(),
            ("{", text) if text.starts_with('"') && self.word(at + 2) == ":" => {
                "There are no maps. Keep pairs in a table, or make a type, as in `struct Pair { name: Text, count: Int }`.".into()
            }
            ("=", ">") if close && ["button", "form", "fn"].contains(&self.word(self.from)) => {
                "Write `->`.".into()
            }
            ("=", ">") if close => {
                "There are no functions without a name. Go through a list or the rows of a table with `for`.".into()
            }
            ("(", "{") => "Leave out the braces, as in `tasks.insert(title: title)`.".into(),
            ("(" | ",", _)
                if identifier_token(next)
                    && self.word(at + 2) == "="
                    && self.word(at + 3) != ">" =>
            {
                format!("Write `{next}: …` with a colon.")
            }
            ("[", _) if within("]", "for") => {
                "Start with `var names: Vec<Text> = []`. Then go through the rows with `for`, and add each with `names += [name]`.".into()
            }
            ("[", _) if after_name && within("]", ":") && self.word(self.from) != "for" => {
                "Write `slice(text, 0, 3)` for the first three. It works on a list too.".into()
            }
            ("]", ".") if close && LISTS.split(' ').any(|word| word == self.word(at + 2)) => {
                "Go through a list with `for`. Add to another one with `names += [name]`.".into()
            }
            ("if", _)
                if at > self.from
                    && before != "else"
                    && self.word(at.wrapping_sub(2)) != "tone"
                    && within("{", "else") =>
            {
                find(WORDS, "if")?.into()
            }
            _ => return None,
        };
        Some(advice)
    }
}

impl Parser<'_> {
    /// The same error, with a better reason if somebody wrote the line as
    /// another language has it. What the parser tripped over can be anything.
    pub(super) fn retell(&mut self, error: anyhow::Error) -> anyhow::Error {
        let mut said: Vec<_> = error.chain().map(ToString::to_string).collect();
        // Why a word is no JSON helps nobody. What should be there comes before it.
        let json = said.len() > 1 && error.root_cause().is::<serde_json::Error>();
        let root = said.pop().unwrap_or_default();
        let advice = if let Some((at, advice)) = self.habit(&root) {
            self.pos = at;
            Some(advice)
        } else if root.ends_with("must return on every path") {
            // This is about the whole function, so it belongs at its name.
            let begins = self.words[..self.pos]
                .iter()
                .rposition(|word| word.1 == "fn");
            self.pos = begins.map_or(self.pos, |at| at + 1);
            None
        } else {
            self.pos -= usize::from(json);
            // These two are about the word that begins the line.
            let begins = root.starts_with("Expected `field`") || root.contains(" declaration");
            let ended = json || root.starts_with("Expected ") && !begins;
            // A `#` is wrong wherever it stands.
            let sign = !identifier_token(self.peek()) && !instead(self.peek()).is_empty();
            self.pos -= usize::from(ended && !sign && self.begins_line());
            json.then(|| said.pop()).flatten()
        };
        let Some(advice) = advice else { return error };
        let said = said.into_iter().rev();
        said.fold(anyhow::anyhow!(advice), anyhow::Error::context)
    }

    /// Whether the mistake is at the end of the line above this word.
    fn begins_line(&self) -> bool {
        let before = self.pos.checked_sub(1).map(|at| self.words[at]);
        before.is_some_and(|(line, last, _)| line < self.words[self.pos].0 && !"{}".contains(last))
    }

    fn habit(&self, root: &str) -> Option<(usize, String)> {
        let lines = [self.pos, self.pos.saturating_sub(1)].map(|at| self.words[at].0);
        lines.into_iter().find_map(|line| {
            let on = |word: &&Token| word.0 == line;
            // Blocks above it can close here, in front of its first word.
            let begins = |word: &Token| on(&word) && word.1 != "}";
            let from = self.words.iter().position(begins)?;
            let until = from + self.words[from..].iter().take_while(on).count();
            let line = Line {
                parser: self,
                from,
                until,
            };
            line.habit().or_else(|| match root {
                "Expected `:`" => line.typed(),
                _ if root.starts_with("Expected an app declaration") => {
                    let here = line.word(self.pos);
                    let advice = find(DECLARED, here).map(|advice| (self.pos, advice.into()));
                    advice.or_else(|| line.alone())
                }
                _ if root.starts_with("Unknown statement") || root == "Expected an identifier" => {
                    line.alone()
                }
                _ => None,
            })
        })
    }
}
