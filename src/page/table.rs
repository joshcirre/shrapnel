//! A `table` on a static page, with the same classes as the live one. Nothing
//! runs here, so what somebody can open has a line of its own below the row.
use super::{Sections, escape, render};
use anyhow::{Context, Result};
use serde_json::Value;
use shrapnel::{play::cells, runtime::Projection};
use std::fmt::Write;

/// Only on a page with a table in it.
pub(super) const STYLE: &str = concat!(
    include_str!("../player/table.css"),
    ".table .button{margin:0}.table .button span{display:inline;margin-left:.4em}.table .end>.tools{display:flex;gap:4px 12px}.hidden-name{position:absolute;width:1px;overflow:hidden;clip-path:inset(50%)}"
);

/// How many letters a text is as wide as. Chinese and a picture count for two,
/// and words in capitals are wider as well. `exactly` is for each letter as it is
/// in the fonts of a computer. The player counts the same way.
fn letters(text: &str, exactly: bool) -> f64 {
    let mut capital = false;
    let hundredths = text.chars().map(|letter| {
        let after = std::mem::replace(&mut capital, letter.is_uppercase());
        let least = if after && capital { 130 } else { 0 };
        match letter {
            '\u{2e80}'.. => 200,
            _ if exactly => width(letter).max(least),
            _ => least.max(100),
        }
    });
    f64::from(hundredths.sum::<u32>()) / 100.0
}

fn width(letter: char) -> u32 {
    match letter {
        '0'..='9' => 112,
        '.' | ',' | ':' | ' ' | 'i' | 'l' => 50,
        '\u{2500}'..='\u{259f}' => 180,
        '%' | 'M' | 'W' | 'm' | 'w' | '\u{2014}' | '\u{2190}'.. => 160,
        _ => 100,
    }
}

fn most(sizes: impl Iterator<Item = f64>) -> f64 {
    sizes.fold(0.0, f64::max)
}

struct Column<'a> {
    name: &'a str,
    class: String,
    letters: f64,
    /// Without a pixel to spare, and with what can wrap on many lines.
    least: f64,
}

fn columns(node: &Value) -> Result<Vec<Column<'_>>> {
    let rows = node["children"].as_array().context("Missing rows")?;
    let right = node["right"].as_array().map_or(&[][..], Vec::as_slice);
    let names = cells(node).context("Missing columns")?;
    let about = (0..names.len()).find(|at| !right.contains(&(*at).into()));
    // A value of so many letters stays on one line. A longer one can wrap at
    // about this width, and sooner where only buttons stand next to it.
    let short = if names.len() > 1 { 16.0 } else { 8.0 };
    let column = |(at, name): (usize, _)| {
        let size = |exactly| {
            let values = rows.iter().filter_map(|row| row["cells"][at].as_str());
            most(
                values
                    .flat_map(str::lines)
                    .map(|line| letters(line, exactly)),
            )
        };
        let letters = size(false);
        let least = if letters <= short { size(true) } else { 0.0 };
        let number = right.contains(&at.into());
        let shape = [
            ("about", Some(at) == about),
            ("number", number),
            (
                "sum",
                number && Some(at) > about && right.len() < 5 && right.last() == Some(&at.into()),
            ),
            ("whole", letters <= short),
        ];
        let shape = shape
            .iter()
            .filter(|(_, holds)| *holds)
            .map(|(class, _)| *class);
        Column {
            name,
            class: shape.collect::<Vec<_>>().join(" "),
            letters: if number { letters } else { letters.min(short) },
            least,
        }
    };
    Ok(names.into_iter().enumerate().map(column).collect())
}

/// What stands at the end of a row is on one line too.
fn tool(node: &Value, projection: &Projection) -> f64 {
    let choice = node["index"].as_u64();
    let text = match choice.and_then(|at| projection.choices.get(at as usize)) {
        Some(choice) if choice.confirm.is_some() => choice.label.clone(),
        Some(choice) => [Some(&*choice.label), choice.detail.as_deref()]
            .into_iter()
            .flatten()
            .collect(),
        None => node["text"].as_str().unwrap_or_default().to_owned(),
    };
    letters(&text, false) * 7.4 + 38.0
}

/// How wide a window has to be for all columns next to each other. Below that,
/// each row is a small block. The player does the same.
fn room(columns: &[Column], ends: f64) -> String {
    let dense = columns.len() > 8;
    let (gap, letter) = if dense { (13.0, 7.2) } else { (21.0, 7.8) };
    let word =
        |name: &str, exactly| most(name.split_whitespace().map(|word| letters(word, exactly)));
    // This counts on an average letter, and has a little to spare.
    let usual = columns.iter().fold(0.0, |sum, column| {
        sum + gap + letter * column.letters.max(word(column.name, false))
    });
    // Without a pixel to spare. What can wrap does so, and a name of a column if
    // it has to.
    let least = |one_line: bool| {
        columns.iter().fold(-gap - 4.0, |sum, column| {
            let name = match one_line && column.class.ends_with("whole") {
                true => letters(column.name, true),
                false => word(column.name, true),
            };
            sum + gap - 1.0 + letter * column.least.max(name)
        })
    };
    let needs = least(false).max(usual);
    let likes = least(true).max(needs);
    let step = |width: f64| (((width + ends - 40.0) / 80.0).ceil() * 80.0 + 40.0).max(280.0);
    let (step, names) = (step(needs), step(likes));
    let mut class = String::from("table");
    if dense {
        class += " dense";
    }
    match columns.len() {
        ..3 if ends == 0.0 => {}
        _ if step > 1000.0 => class += " too-wide",
        _ if names == step => class += &format!(" upto-{step}"),
        _ if names > 1000.0 => class += &format!(" upto-{step} names"),
        _ => class += &format!(" upto-{step} names-{names}"),
    }
    if needs > 700.0 {
        class += " over-page";
    } else if likes > 700.0 {
        class += " names-over-page";
    }
    class
}

pub(super) fn table(
    out: &mut String,
    node: &Value,
    projection: &Projection,
    first_child: usize,
    sections: &mut Sections,
) -> Result<()> {
    let columns = columns(node)?;
    let rows = node["children"].as_array().context("Missing rows")?;
    // What opens below a row, and what stands at its end.
    let tools = |row: &Value| -> (Vec<Value>, Vec<Value>) {
        let parts = row["children"].as_array().cloned().unwrap_or_default();
        let opens = |part: &Value| matches!(part["kind"].as_str(), Some("details" | "copy"));
        parts.into_iter().partition(opens)
    };
    let size = |row: &Value| tools(row).1.iter().map(|part| tool(part, projection)).sum();
    let width = most(rows.iter().map(size));
    let ends = width > 0.0;
    write!(
        out,
        r#"<div class="{}"><table role="table"><thead role="rowgroup"><tr role="row">"#,
        room(&columns, width)
    )?;
    for Column { name, class, .. } in &columns {
        let name = escape(name);
        write!(
            out,
            r#"<th class="{class}" scope="col" role="columnheader">{name}</th>"#
        )?;
    }
    if ends {
        out.push_str(r#"<th class="end" scope="col" role="columnheader"><span class="hidden-name">Actions</span></th>"#);
    }
    out.push_str("</tr></thead>");
    for row in rows {
        let tone = row["tone"].as_str().unwrap_or("normal");
        write!(
            out,
            r#"<tbody role="rowgroup"><tr class="{tone}" data-tone="{tone}" role="row">"#
        )?;
        for (text, Column { name, class, .. }) in cells(row).into_iter().flatten().zip(&columns) {
            let blank = if text.trim().is_empty() { " blank" } else { "" };
            let lines = if text.contains('\n') { " lines" } else { "" };
            let (name, text) = (escape(name), escape(text));
            write!(
                out,
                r#"<td class="{class}{blank}{lines}" data-name="{name}" role="cell">{text}</td>"#
            )?;
        }
        let (below, beside) = tools(row);
        if ends {
            let blank = if beside.is_empty() { " blank" } else { "" };
            write!(
                out,
                r#"<td class="end{blank}" role="cell"><div class="tools">"#
            )?;
            render(out, &beside, projection, first_child, sections)?;
            out.push_str("</div></td>");
        }
        out.push_str("</tr>");
        if !below.is_empty() {
            let all = columns.len() + usize::from(ends);
            write!(
                out,
                r#"<tr class="more" role="row"><td colspan="{all}" role="cell">"#
            )?;
            render(out, &below, projection, first_child, sections)?;
            out.push_str("</td></tr>");
        }
        out.push_str("</tbody>");
    }
    out.push_str("</table></div>");
    Ok(())
}
