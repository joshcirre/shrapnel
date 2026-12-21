//! Run random programs twice: once with functions that change rows, and once
//! with what they do written out wherever one is called. Both have to leave the
//! same rows, reads and dice behind, and stop at the same mistake.
use super::*;

const NAMES: [&str; 6] = ["k", "v", "w", "q", "f", "d"];

/// Each function has a list of its own, with this in it at first.
const LIST: &str = "[\"a\", \"text 2\"]";

struct Helper {
    gives: bool,
    /// The lines before it can be done early, and the ones after that.
    parts: [String; 2],
    early: String,
    results: [String; 2],
}

/// A function that can call the ones before it. `@` marks a call.
fn helper(dice: &mut Dice, helpers: &[Helper]) -> Helper {
    let gives = dice.one_in(2);
    let mut part = |deepest: usize| {
        let mut writer = writer(&mut *dice, 100 * (helpers.len() + 1) + 50 * deepest);
        let around = format!("r{}", writer.names);
        // What it was asked to change, if it is there.
        writer.line(1, &format!("for {around} in rows where {around}.id == k:"));
        writer.around.push(around);
        writer.steps(2, 2 + deepest);
        writer.line(2, "log.insert(n: v)");
        if writer.dice.one_in(3) {
            writer.line(2, "say \"{v} {w}\"");
        }
        writer.around.pop();
        writer.steps(1, 1 + deepest);
        match writer.dice.roll(4) {
            0 => writer.line(1, "v = log.insert(n: v)"),
            _ => writer.line(1, "log.insert(n: v)"),
        }
        let code = std::mem::take(&mut writer.code);
        sprinkle(writer.dice, &code, helpers)
    };
    let parts = [part(0), part(1)];
    let mut writer = writer(dice, 0);
    let early = writer.value(4, None);
    let mut result = || match writer.dice.one_in(4) {
        true => "log.insert(n: k)".to_owned(),
        false => writer.value(0, None),
    };
    Helper {
        gives,
        early,
        results: [result(), result()],
        parts,
    }
}

fn writer(dice: &mut Dice, names: usize) -> Writer<'_> {
    Writer {
        dice,
        code: String::new(),
        names,
        action: true,
        timeless: true,
        around: vec![],
    }
}

fn depth(line: &str) -> usize {
    (line.len() - line.trim_start().len()) / 4
}

/// Put calls between the lines of a program, some of them in a loop over the
/// rows that they change.
fn sprinkle(dice: &mut Dice, code: &str, helpers: &[Helper]) -> String {
    let mut out: Vec<String> = vec![];
    for line in code.lines() {
        out.push(line.to_owned());
        if helpers.is_empty() || !dice.one_in(3) || line.trim() == "else:" {
            continue;
        }
        let at = depth(line) + usize::from(line.ends_with(':'));
        let mut within = at;
        let mut around = vec![];
        for line in out.iter().rev().filter(|line| !line.contains('@')) {
            if depth(line) >= within {
                continue;
            }
            within = depth(line);
            if let Some((row, _)) = line
                .trim()
                .strip_prefix("for ")
                .and_then(|l| l.split_once(" in "))
            {
                around.push(row.to_owned());
            }
        }
        let mut writer = writer(dice, 0);
        writer.around = around;
        let row = writer.around.last().map(|row| format!("{row}.id"));
        let first = match row.filter(|_| !writer.dice.one_in(3)) {
            Some(row) => row,
            None => writer.value(0, None),
        };
        let args = [0, 2, 3, 4].map(|kind| writer.value(kind, None));
        let which = writer.dice.roll(helpers.len());
        let how = match helpers[which].gives {
            true => writer
                .dice
                .pick(&["", "v = ", "v += ", "v -= ", "let c = "]),
            false => "",
        };
        let args = args.join("|");
        out.push(format!(
            "{}@{which}|{how}|{first}|{args}|d",
            "    ".repeat(at)
        ));
    }
    out.join("\n") + "\n"
}

/// The lines with every call in them, or with what is called in its place.
fn expand(code: &str, helpers: &[Helper], inline: bool, fresh: &mut usize) -> String {
    let mut out = String::new();
    for line in code.lines() {
        let indent = "    ".repeat(depth(line));
        let Some(call) = line.trim().strip_prefix('@') else {
            out += &format!("{line}\n");
            continue;
        };
        let parts: Vec<_> = call.split('|').collect();
        let (which, how, args) = (parts[0].parse::<usize>().unwrap(), parts[1], &parts[2..]);
        *fresh += 1;
        let how = how.replace('c', &format!("c{fresh}"));
        if !inline {
            out += &format!("{indent}{how}h{which}({})\n", args.join(", "));
            continue;
        }
        let end = format!("_{fresh}");
        for (name, arg) in NAMES.iter().zip(args) {
            let word = if *name == "v" { "var" } else { "let" };
            out += &format!("{indent}{word} {name}{end} = {arg}\n");
        }
        out += &format!("{indent}var l{end} = {LIST}\n");
        let body = written_out(&helpers[which], helpers, fresh);
        for line in renamed(&body, &end).lines() {
            out += &format!("{indent}{}\n", &line[4..]);
        }
        if !how.is_empty() {
            out += &format!("{indent}{how}out{end}\n");
        }
    }
    out
}

/// What it does without `return`.
fn written_out(helper: &Helper, helpers: &[Helper], fresh: &mut usize) -> String {
    let [first, second] = helper
        .parts
        .each_ref()
        .map(|part| expand(part, helpers, true, fresh));
    let set = |indent: &str, value: &str| {
        if !helper.gives {
            return format!("{indent}v = v\n");
        }
        if value.contains("insert") {
            return format!("{indent}let new = {value}\n{indent}out = new\n");
        }
        format!("{indent}out = {value}\n")
    };
    let deeper: String = second.lines().map(|line| format!("    {line}\n")).collect();
    format!(
        "    var out = 0\n{first}    if {}:\n{}    else:\n{deeper}{}",
        helper.early,
        set("        ", &helper.results[0]),
        set("        ", &helper.results[1]),
    )
}

/// Every name that it makes, with something behind it.
fn renamed(code: &str, end: &str) -> String {
    let mut out = String::new();
    let mut rest = code;
    while let Some(first) = rest.chars().next() {
        let word = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let (word, after) = rest.split_at(word.unwrap_or(rest.len()).max(first.len_utf8()));
        let row = word.len() > 1
            && word.starts_with(['r', 'o', 't', 'i'])
            && word[1..].bytes().all(|b| b.is_ascii_digit());
        let own = NAMES.contains(&word) || row || matches!(word, "out" | "new" | "l");
        out += word;
        if own && !out[..out.len() - word.len()].ends_with('.') {
            out += end;
        }
        rest = after;
    }
    out
}

/// One program in both ways.
fn both(dice: &mut Dice) -> [String; 2] {
    let mut helpers = vec![];
    for _ in 0..1 + dice.roll(3) {
        let next = helper(dice, &helpers);
        helpers.push(next);
    }
    let mut main = writer(dice, 0);
    let short = main.dice.one_in(2);
    main.body(short);
    let code = std::mem::take(&mut main.code);
    let (names, code) = code.split_at(code.find("    let d").unwrap());
    let mut code = format!("{names}{}", sprinkle(dice, code, &helpers));
    for at in 0..helpers.len() {
        code += &format!("    @{at}||v|k|w|q|f|d\n");
    }
    let needs = "    needs rows.write, other.write, log.write\n";
    let spark = format!("\npub(web) spark work():\n{needs}");
    let mut called = BEFORE.to_owned();
    for (at, helper) in helpers.iter().enumerate() {
        let mut fresh = 1000;
        let [first, second] = helper
            .parts
            .each_ref()
            .map(|part| expand(part, &helpers, false, &mut fresh));
        let (arrow, results) = match helper.gives {
            true => (
                " -> Int",
                helper.results.each_ref().map(|r| format!(" {r}")),
            ),
            false => ("", [String::new(), String::new()]),
        };
        called += &format!(
            "\nfn h{at}(k: Int, v0: Int, w: Text, q: Kind, f: Bool, d: Date){arrow}:\n{needs}    var v = v0\n    var l = {LIST}\n{first}    if {}:\n        return{}\n{second}    return{}\n",
            helper.early, results[0], results[1],
        );
    }
    let inline = format!("{BEFORE}{spark}{}", expand(&code, &helpers, true, &mut 0));
    called += &format!("{spark}{}", expand(&code, &helpers, false, &mut 0));
    // These can be none, and then nothing can be done with them.
    let there = [
        ("number(\"2\")", "len(\"aa\")"),
        ("rows.min(due)", "(rows.min(due) ?? d)"),
        ("other.max(at)", "(other.max(at) ?? now())"),
    ];
    [called, inline].map(|source| {
        let there = there.iter();
        there.fold(source, |source, (old, new)| source.replace(old, new))
    })
}

#[test]
fn a_function_that_writes_does_what_it_says_written_out() {
    let rounds = rounds().unwrap_or(0..120);
    let (mut compiled, mut indexed, mut failed, mut changed, mut spent) = (0, 0, 0, 0, 0);
    for round in rounds.clone() {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ ((round + 1) * 0x7654_3211));
        dice.roll(2);
        let sources = both(&mut dice);
        let [called, inline] = sources.each_ref().map(|source| compile(source));
        assert!(
            called.is_ok() == inline.is_ok(),
            "round {round}: {:?}\n{:?}\n{}\n{}",
            called.err(),
            inline.err(),
            sources[0],
            sources[1]
        );
        let (Ok(called), Ok(inline)) = (called, inline) else {
            continue;
        };
        compiled += 1;
        for size in [dice.roll(SMALL), SMALL + dice.roll(30), 60 + dice.roll(40)] {
            let (count, seed) = (dice.roll(8), dice.roll(99) as u64);
            let data =
                json!({"rows": rows(&mut dice, size, 4), "other": rows(&mut dice, count, 8)});
            let mut state = called.seed(&data.to_string()).unwrap();
            let now = "2026-01-01T09:00:00".into();
            state.clock = Some(Clock { now, seed });
            let before = format!("{}", json!(state));
            let mut ran = vec![];
            for app in [&called, &inline] {
                for plain in [true, false] {
                    PLAIN.set(plain);
                    ran.push(run(app, &state, true, false));
                }
            }
            if ran
                .iter()
                .any(|(ran, ..)| ran.said.contains(halt::EXHAUSTED))
            {
                spent += 1;
                continue;
            }
            // A mistake has a place in the program, and that is another one.
            let said: Vec<_> = ran.iter().map(|(ran, ..)| message(&ran.said)).collect();
            for other in &said[1..] {
                assert!(
                    said[0] == *other,
                    "round {round}, {size} rows\n{}\n{}\n{}\n{other}",
                    sources[0],
                    sources[1],
                    said[0]
                );
            }
            assert_eq!(before, format!("{}", json!(state)));
            let fails = ran[0].0.said.starts_with("Halt");
            failed += usize::from(fails);
            indexed += usize::from(ran[1].2);
            changed += usize::from(!fails);
        }
    }
    println!(
        "{compiled} compiled, {changed} runs changed rows, {indexed} had an index, {failed} \
         failed, {spent} had too much to do"
    );
    let total = usize::try_from(rounds.end - rounds.start).unwrap();
    assert!(compiled * 4 > total && changed > total / 4 && indexed > total / 8 && failed > 0);
}

fn message(said: &str) -> &str {
    let message = said
        .strip_prefix("Halt")
        .and_then(|rest| rest.split_once("message: "));
    message.map_or(said, |(_, rest)| rest.split("\", ").next().unwrap())
}
