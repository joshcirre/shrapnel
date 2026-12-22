//! Compile a small, finite web screen to public HTML. Only the rendered
//! web projection is published. Actions execute locally at build time.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{
    address,
    language::{compile_file, read_drill_seed, read_seed, section_id, site_link, site_path},
    play::Request,
    room::App,
    runtime::{Projection, measured},
};
use std::{
    collections::BTreeSet,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

mod table;

#[derive(Args)]
pub struct Options {
    /// Public HTML file to generate or replace
    #[arg(long, default_value = "target/page/index.html")]
    out: PathBuf,
    /// Site-relative path of an additional stylesheet, e.g. /assets/site.css
    #[arg(long, value_parser = site_path)]
    stylesheet: Option<String>,
    /// Optional trusted, root-relative module for progressive enhancement
    #[arg(long, value_parser = site_path)]
    module: Option<String>,
    /// Site-relative path of a favicon
    #[arg(long, value_parser = site_path)]
    icon: Option<String>,
    /// Page summary for search engines
    #[arg(long)]
    description: Option<String>,
}

const MAX_PAGES: usize = 64;
const MAX_BYTES: usize = 4 * 1024 * 1024;

// The root is last. A targeted branch hides it, including on browsers that
// lack :has(). Back/forward, bookmarks and keyboard activation work natively.
pub(crate) const BASE: &str = r#"body{font:1rem/1.5 system-ui;max-width:70rem;margin:auto;padding:1.5rem}img{max-width:100%}pre{overflow:auto}.row,.nav,.footer{display:flex;gap:1rem;flex-wrap:wrap}.button,.rewind{display:inline-block;margin:1em 1em 1em 0}.button span{display:block}.metric,.fact{display:flex;gap:.6em}.checkpoint{display:none}.checkpoint:target,.checkpoint:last-of-type{display:block}.checkpoint:target~.checkpoint:last-of-type{display:none}.checkpoint:has(.section:target){display:block}.checkpoint:has(.section:target)~.checkpoint:last-of-type{display:none}"#;

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[derive(Default)]
struct Sections {
    step: usize,
    names: BTreeSet<String>,
    links: BTreeSet<String>,
}

impl Sections {
    fn anchor(&self, name: &str) -> String {
        if self.step == 0 {
            name.to_owned()
        } else {
            format!("step-{}--{name}", self.step)
        }
    }
}

fn render(
    out: &mut String,
    nodes: &[Value],
    projection: &Projection,
    first_child: usize,
    sections: &mut Sections,
) -> Result<()> {
    for node in nodes {
        let kind = node["kind"].as_str().context("Missing screen element")?;
        let tone = node["tone"].as_str().unwrap_or("normal");
        let text = escape(node["text"].as_str().unwrap_or_default());
        let class = format!(r#"class="{kind}" data-tone="{tone}""#);
        match kind {
            // A browser prints this page itself, so `print` is only its content.
            "section" | "nav" | "header" | "footer" | "row" | "grid" | "stack" | "split"
            | "panel" | "notice" | "print" => {
                let tag = match kind {
                    "section" | "nav" | "header" | "footer" => kind,
                    _ => "div",
                };
                if kind == "section" {
                    let name = section_id(node["id"].as_str().context("Missing section name")?)?;
                    ensure!(
                        sections.names.insert(name.clone()),
                        "Duplicate section {name}"
                    );
                    write!(
                        out,
                        r#"<section {class} id="{}" tabindex="-1">"#,
                        sections.anchor(&name)
                    )?;
                } else {
                    write!(out, "<{tag} {class}>")?;
                }
                render(
                    out,
                    node["children"].as_array().context("Missing children")?,
                    projection,
                    first_child,
                    sections,
                )?;
                write!(out, "</{tag}>")?;
            }
            "title" | "heading" | "label" | "badge" | "text" | "caption" => {
                let tag = match kind {
                    "title" => "h1",
                    "heading" => "h2",
                    "label" | "badge" => "span",
                    _ => "p",
                };
                write!(out, "<{tag} {class}>{text}</{tag}>")?;
            }
            "code" => write!(out, "<pre {class}><code>{text}</code></pre>")?,
            "rule" => out.push_str("<hr>"),
            "table" => table::table(out, node, projection, first_child, sections)?,
            "image" | "link" => {
                let image = kind == "image";
                if image {
                    let path = site_path(node["src"].as_str().context("Missing site path")?)?;
                    write!(out, r#"<img {class} src="{path}" alt="{text}">"#)?;
                } else if node.get("href").is_none() {
                    // There was no address to go to.
                    write!(out, "<span {class}>{text}</span>")?;
                } else {
                    let target = node["href"].as_str().context("Missing link target")?;
                    let mut path = if address::opens(target) {
                        escape(target)
                    } else {
                        site_link(target)?
                    };
                    if let Some(name) = path.strip_prefix('#') {
                        sections.links.insert(name.to_owned());
                        path = format!("#{}", sections.anchor(name));
                    }
                    write!(out, r#"<a {class} href="{path}">{text}</a>"#)?;
                }
            }
            "fact" | "metric" => {
                let value = match &node["value"] {
                    Value::String(s) => escape(s),
                    Value::Number(n) => {
                        let digits = node["decimals"].as_u64().map(|digits| digits as u32);
                        let unit = node["unit"].as_str();
                        match n.as_i64() {
                            Some(n) if digits.is_some() || unit.is_some() => {
                                escape(&measured(n, digits, unit.unwrap_or_default()))
                            }
                            _ => n.to_string(),
                        }
                    }
                    _ => bail!("Missing {kind} value"),
                };
                write!(
                    out,
                    "<div {class}><span>{text}</span><strong>{value}</strong></div>"
                )?;
            }
            "button" => {
                let i = node["index"].as_u64().context("Missing button index")? as usize;
                let choice = projection.choices.get(i).context("Missing choice")?;
                let label = escape(&choice.label);
                let tone = match &choice.tone {
                    Some(tone) => format!(" data-tone={}", json!(tone)),
                    None => String::new(),
                };
                // Nothing runs on this page, so it asks with what HTML has.
                if let Some(question) = &choice.confirm {
                    let question = escape(question);
                    write!(
                        out,
                        r#"<details class="ask"{tone}><summary>{label}</summary><p>{question}</p>"#
                    )?;
                }
                let step = first_child + i;
                write!(
                    out,
                    r##"<a class="button"{tone} href="#step-{step}"><strong>{label}</strong>"##
                )?;
                if let Some(detail) = &choice.detail {
                    write!(out, "<span>{}</span>", escape(detail))?;
                }
                out.push_str("</a>");
                if choice.confirm.is_some() {
                    out.push_str("</details>");
                }
            }
            // Nothing runs on this page, so somebody selects the text.
            "copy" => {
                let value = escape(node["value"].as_str().unwrap_or_default());
                write!(
                    out,
                    r#"<details class="copy"><summary>{text}</summary><pre>{value}</pre></details>"#
                )?;
            }
            // Nobody can ask for it later either, so all of it is in the link.
            "save" => {
                let number = node["number"].as_u64().context("Missing file number")?;
                let file = projection.files.get(number as usize - 1);
                let file = file.context("Missing file")?;
                let data = file.text.as_ref().context(
                    "The files on this page take too much. Use pack for the full player.",
                )?;
                ensure!(
                    data.len() <= MAX_BYTES,
                    "Page exceeds 4 MiB. Use pack instead."
                );
                write!(
                    out,
                    r#"<a class="save" download="{}" href="data:text/csv;charset=utf-8;base64,{}">{text}</a>"#,
                    escape(&file.name),
                    STANDARD.encode(data)
                )?;
            }
            "details" => {
                write!(out, "<details {class}><summary>{text}</summary>")?;
                let children = node["children"].as_array().context("Missing children")?;
                render(out, children, projection, first_child, sections)?;
                out.push_str("</details>");
            }
            "tabs" | "search" => bail!(
                "Static pages do not support {kind}, because nothing runs in them. Use `section` with links to it, or use pack for the full player."
            ),
            _ => bail!("Static pages do not support {kind}. Use pack for the full player."),
        }
        ensure!(
            out.len() <= MAX_BYTES,
            "Page exceeds 4 MiB. Use pack instead."
        );
    }
    Ok(())
}

pub(crate) fn body(projection: &Projection, step: usize, first_child: usize) -> Result<String> {
    let mut section = format!(r#"<main class="checkpoint" id="step-{step}" tabindex="-1">"#);
    let mut sections = Sections {
        step,
        ..Default::default()
    };
    render(
        &mut section,
        &projection.elements,
        projection,
        first_child,
        &mut sections,
    )?;
    if let Some(name) = sections.links.difference(&sections.names).next() {
        bail!("No section named {name} at checkpoint {step}");
    }
    Ok(section)
}

pub(crate) fn sibling(path: &Path, icon: Option<String>, description: &str) -> Result<String> {
    let options = Options {
        out: PathBuf::from("index.html"),
        module: None,
        icon,
        stylesheet: Some("/assets/site.css".into()),
        description: Some(description.into()),
    };
    Ok(document(path, &options)?.0)
}

fn document(path: &Path, options: &Options) -> Result<(String, usize, usize)> {
    ensure!(
        path.extension().is_some_and(|e| e == "shr"),
        "Build a page from a .shr file"
    );
    ensure!(
        options.out.extension().is_some_and(|e| e == "html"),
        "Write pages to an .html file"
    );
    let program = compile_file(path)?;
    ensure!(
        !program.uses_clock,
        "A static page is made once, so it can't show the date or roll dice. Use pack for the full player."
    );
    let grants = program.grants();
    let own = read_drill_seed(path)?;
    let (app, _) = App::checked(program, grants, &read_seed(path)?, own.as_deref(), None)?;
    let player = app.into_player()?;
    // Examples were written for the app's rows, not for a customer's own.
    let tests = match own {
        Some(_) => 0,
        None => player.examples()?.len(),
    };
    let mut html = String::from(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">",
    );
    if let Some(summary) = &options.description {
        write!(
            html,
            r#"<meta name="description" content="{}">"#,
            escape(summary)
        )?;
    }
    write!(html, "<style>{BASE}</style>")?;
    if let Some(path) = &options.stylesheet {
        write!(html, r#"<link rel="stylesheet" href="{path}">"#)?;
    }
    if let Some(path) = &options.icon {
        write!(html, r#"<link rel="icon" href="{path}">"#)?;
    }
    if let Some(path) = &options.module {
        write!(html, r#"<script type="module" src="{path}"></script>"#)?;
    }
    let mut paths = vec![(Vec::new(), None)];
    let mut pages = Vec::new();
    let mut bytes = html.len();
    while pages.len() < paths.len() {
        let step = pages.len();
        let (picks, parent) = paths[step].clone();
        let frame = player
            .still(Request {
                picks: picks.clone(),
                ..Default::default()
            })
            .with_context(|| format!("Building web choices {picks:?}"))?;
        if step == 0 {
            write!(
                html,
                "<title>{}</title></head>\n<body data-workspace=\"{}\">\n",
                escape(&frame.title),
                escape(&frame.run.workspace)
            )?;
        }
        let first_child = paths.len();
        let count = frame.projection.choices.len();
        ensure!(
            first_child + count <= MAX_PAGES,
            "A static page can have at most {MAX_PAGES} checkpoints. Use pack for open-ended screens."
        );
        let mut section = body(&frame.projection, step, first_child)?;
        if let Some(parent) = parent {
            write!(
                section,
                r##"<a class="rewind" href="#step-{parent}">Rewind one step</a>"##
            )?;
        }
        section.push_str("</main>\n");
        bytes += section.len();
        ensure!(bytes <= MAX_BYTES, "Page exceeds 4 MiB. Use pack instead.");
        pages.push(section);
        for pick in 1..=count {
            let mut next = picks.clone();
            next.push(pick);
            paths.push((next, Some(step)));
        }
    }
    if pages.iter().any(|section| section.contains("<table ")) {
        html = html.replacen("</style>", &format!("{}</style>", table::STYLE), 1);
    }
    for section in pages.iter().rev() {
        html.push_str(section);
    }
    html.push_str("</body></html>\n");
    ensure!(
        html.len() <= MAX_BYTES,
        "Page exceeds 4 MiB. Use pack instead."
    );
    Ok((html, pages.len(), tests))
}

pub fn build(path: PathBuf, options: Options) -> Result<Value> {
    let (html, checkpoints, tests) = document(&path, &options)?;
    if let Some(dir) = options.out.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&options.out, &html)?;
    Ok(json!({"file":options.out,"bytes":html.len(),"checkpoints":checkpoints,"examples":tests}))
}
