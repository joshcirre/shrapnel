//! Online and portable builds share a renderer and an explicit list of
//! public inputs. Inline only the typed asset paths the renderer emits.
use super::files::{GENERATOR, Output};
use crate::page::{BASE, escape};
use crate::{assets::digest, pack};
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use sha2::{Digest, Sha256};
use shrapnel::language::browser::Browser;
use std::fmt::Write;

pub(super) fn headers(name: &str, options: &super::Options, spec: &Browser) -> String {
    let projects = !options.projects.is_empty();
    let practice = !options.practices.is_empty();
    let (mut script, mut style) = (String::new(), String::new());
    let image = if projects || practice { " data:" } else { "" };
    for (enabled, js, css) in [
        (projects, pack::SCRIPT.as_str(), pack::STYLE),
        (practice, &crate::live::PRACTICE, &super::practice::STYLE),
    ] {
        if enabled {
            script.push_str(&format!(" {}", digest(js)));
            style.push_str(&format!(" {}", digest(css)));
        }
    }
    let hash = digest(BASE);
    let mut headers = format!(
        "/*\n  Content-Security-Policy: default-src 'none'; connect-src 'self'; script-src 'self' 'wasm-unsafe-eval'{script}; img-src 'self'{image}; font-src 'self'; style-src 'self' {hash}{style}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\n  X-Content-Type-Options: nosniff\n  Referrer-Policy: no-referrer\n  Permissions-Policy: camera=(), microphone=(), geolocation=()\n  X-Frame-Options: DENY\n  Cache-Control: public, max-age=0, must-revalidate\n\n/portable/*\n  Content-Disposition: attachment; filename=\"{name}.html\"\n"
    );
    // Static hosts can serve an unknown .shrun extension as inline text.
    // Keep the review open when the visitor downloads the public example.
    if let Some(recording) = &spec.recovery {
        let file = &recording.download;
        headers.push_str(&format!(
            "\n/{file}\n  Content-Type: application/octet-stream\n  Content-Disposition: attachment; filename=\"{file}\"\n",
        ));
    }
    headers
}

pub(super) fn uri(name: &str, files: &Output) -> Result<String> {
    let bytes = files
        .0
        .get(name)
        .with_context(|| format!("Undeclared offline asset {name}"))?;
    let mime = match name.rsplit('.').next() {
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("jpg") => "image/jpeg",
        Some("woff2") => "font/woff2",
        _ => "text/plain",
    };
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

// No regular expressions over HTML. Only rewrite exact attributes produced
// by the renderer. Escaped text and file contents cannot add attributes.
pub(super) fn offline_body(mut html: String, spec: &Browser, output: &Output) -> Result<String> {
    html = html.replace("href=\"/\"", "href=\"#step-0\"");
    let start = spec
        .replay
        .as_ref()
        .map(|x| &x.section)
        .or_else(|| spec.recovery.as_ref().map(|x| &x.section))
        .or_else(|| spec.comparison.as_ref().map(|x| &x.section))
        .or_else(|| spec.timeline.as_ref().map(|x| &x.section))
        .or_else(|| spec.editor.as_ref().map(|x| &x.section))
        .context("Missing interactive section")?;
    html = html.replace("href=\"/portable/\"", &format!("href=\"#{start}\""));
    for name in &spec.sources {
        let path = super::source_path(name);
        let pattern = format!("href=\"/{path}\"");
        if html.contains(&pattern) {
            let download = uri(&path, output)?;
            html = html.replace(
                &pattern,
                &format!("data-source=\"{name}\" download=\"{name}\" href=\"{download}\""),
            );
        }
    }
    for name in spec.assets.iter().chain(&spec.icon) {
        let pattern = format!("src=\"/{name}\"");
        if html.contains(&pattern) {
            html = html.replace(&pattern, &format!("src=\"{}\"", uri(name, output)?));
        }
    }
    ensure!(
        !html.contains("href=\"/") && !html.contains("src=\"/"),
        "Unbundled offline link or image. Add it to sources or assets, or use audience online and audience offline"
    );
    Ok(html)
}

pub(super) fn offline_style(css: &str, spec: &Browser, output: &Output) -> Result<String> {
    let mut style = format!("{BASE}\n{css}");
    for name in spec.assets.iter().chain(&spec.icon) {
        for quote in ["\"", "'", ""] {
            let path = format!("url({quote}/{name}{quote})");
            if style.contains(&path) {
                style = style.replace(&path, &format!("url(\"{}\")", uri(name, output)?));
            }
        }
    }
    ensure!(
        !style.to_ascii_lowercase().contains("</style"),
        "Unexpected closing tag in CSS"
    );
    for part in style.split("url(").skip(1) {
        ensure!(
            part.trim_start_matches(['\'', '"', ' '])
                .starts_with("data:"),
            "Unbundled CSS asset. Use a declared root-relative URL"
        );
    }
    Ok(style)
}

pub(super) fn styles(spec: &Browser) -> &'static str {
    match &spec.recovery {
        Some(r) if r.simulate => "assets/simulation.css",
        Some(_) => "assets/recovery.css",
        None => "assets/site.css",
    }
}

pub(super) fn module(spec: &Browser) -> &'static str {
    match &spec.recovery {
        Some(r) if r.simulate => "assets/simulation.js",
        Some(_) => "assets/recovery.js",
        None => "assets/lab.js",
    }
}

/// Keep the HTML preload and compiler-generated loader in lockstep, including
/// when an older cached page first encounters the new loader.
pub(super) struct Interpreter<'a> {
    pub url: String,
    pub integrity: String,
    bytes: &'a [u8],
}

impl<'a> Interpreter<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        let hash = Sha256::digest(bytes);
        Self {
            url: format!("/assets/playback.wasm?v={}", URL_SAFE_NO_PAD.encode(hash)),
            integrity: format!("sha256-{}", STANDARD.encode(hash)),
            bytes,
        }
    }
}

pub(super) struct Page<'a> {
    pub workspace: &'a str,
    pub title: &'a str,
    pub spec: &'a Browser,
    pub assets: &'a Output,
    pub bindings: &'a serde_json::Value,
    pub script: &'a str,
    pub interpreter: &'a Interpreter<'a>,
}

impl Page<'_> {
    pub fn html(&self, content: &str, offline: Option<&str>) -> Result<String> {
        let mut head = String::from(GENERATOR);
        let title = escape(self.title);
        let description = escape(self.spec.description.as_deref().unwrap_or(self.title));
        write!(
            head,
            r#"<title>{title}</title><meta name="description" content="{description}">"#
        )?;
        let manifest = if let Some(css) = offline {
            let js = self.script;
            let compressed = miniz_oxide::deflate::compress_to_vec_zlib(self.interpreter.bytes, 9);
            let mut data = self.bindings.clone();
            data["wasm"] = STANDARD.encode(compressed).into();
            let policy = format!(
                "default-src 'none'; base-uri 'none'; form-action 'none'; img-src data:; font-src data:; style-src {}; script-src 'wasm-unsafe-eval' {}",
                digest(css),
                digest(js)
            );
            write!(
                head,
                r#"<meta http-equiv="Content-Security-Policy" content="{policy}"><style>{css}</style><script type="module">{js}</script>"#
            )?;
            data.to_string()
        } else {
            // Match the fixed same-origin fetch in compileInterpreter().
            write!(
                head,
                r#"<link rel="preload" href="{}" as="fetch" type="application/wasm" media="(scripting: enabled)">"#,
                self.interpreter.url,
            )?;
            // Use only a declared font referenced by the stylesheet. Don't
            // preload a whole family of unused weights.
            let css = self
                .assets
                .0
                .get(styles(self.spec))
                .context("Missing site stylesheet")?;
            let css = std::str::from_utf8(css)?;
            if let Some(font) = self.spec.assets.iter().find(|name| {
                name.ends_with(".woff2")
                    && ["\"", "'", ""]
                        .iter()
                        .any(|quote| css.contains(&format!("url({quote}/{name}{quote})")))
            }) {
                write!(
                    head,
                    r#"<link rel="preload" href="/{}" as="font" type="font/woff2" crossorigin>"#,
                    escape(font)
                )?;
            }
            let style = styles(self.spec);
            let bridge = module(self.spec);
            let style_hash = URL_SAFE_NO_PAD.encode(Sha256::digest(css.as_bytes()));
            let bridge_hash = URL_SAFE_NO_PAD.encode(Sha256::digest(self.script.as_bytes()));
            write!(
                head,
                r#"<style>{BASE}</style><link rel="stylesheet" href="/{style}?v={style_hash}"><script type="module" src="/{bridge}?v={bridge_hash}"></script>"#
            )?;
            if let Some((url, alt)) = &self.spec.preview {
                write!(
                    head,
                    r#"<meta property="og:type" content="website"><meta property="og:site_name" content="{}"><meta property="og:title" content="{title}"><meta property="og:description" content="{description}"><meta property="og:image" content="{}"><meta property="og:image:alt" content="{}"><meta name="twitter:card" content="summary_large_image">"#,
                    escape(self.workspace),
                    escape(url),
                    escape(alt)
                )?;
            }
            self.bindings.to_string()
        };
        if let Some(icon) = &self.spec.icon {
            let path = if offline.is_some() {
                uri(icon, self.assets)?
            } else {
                format!("/{icon}")
            };
            write!(head, r#"<link rel="icon" href="{path}">"#)?;
        }
        // Data goes after the visible screen, outside all executable source.
        let manifest = manifest.replace('&', "\\u0026").replace('<', "\\u003c");
        Ok(format!(
            "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">{head}</head>\n<body data-workspace=\"{}\">\n{content}</main>\n<template data-shrapnel>{manifest}</template>\n</body></html>\n",
            escape(self.workspace)
        ))
    }
}
