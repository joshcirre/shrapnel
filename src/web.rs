use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use shrapnel::{
    runtime::{Call, Row},
    store::Store,
};
use std::io::{Read, Write};
use tiny_http_dh::{Header, Method, Request, Response, Server};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum RequestBody {
    State {
        branch: String,
    },
    Fork {
        name: String,
        at: i64,
    },
    Preview {
        branch: String,
        action: String,
        args: Row,
        at: i64,
    },
    Call {
        branch: String,
        action: String,
        args: Row,
        at: i64,
    },
    Resume {
        id: i64,
        step: usize,
        reply: Value,
    },
    Replay {
        id: i64,
    },
    Drive {
        id: i64,
        step: usize,
    },
    Branch {
        id: i64,
        name: String,
        after: usize,
    },
    Apply {
        branch: String,
        proposals: Vec<i64>,
    },
}

fn api(req: &mut Request, store: &mut Store, model_stdio: bool) -> Result<Value> {
    ensure!(
        req.headers()
            .iter()
            .any(|h| h.field.equiv("X-Shrapnel") && h.value.as_str() == "local"),
        "Use the local application"
    );
    let mut body = vec![];
    req.as_reader().take(65537).read_to_end(&mut body)?;
    ensure!(body.len() <= 65536, "Request too large");
    match serde_json::from_slice(&body)? {
        RequestBody::State { branch } => {
            let mut value = store.state(&branch)?;
            if model_stdio {
                value["model_connected"] = json!(true);
            }
            Ok(value)
        }
        RequestBody::Drive { id, step } => {
            ensure!(model_stdio, "No model host connected");
            let result = crate::drive::run(store, id, 8, Some(step), None);
            // Release the adapter even if the model returned invalid JSON.
            let told = writeln!(std::io::stdout(), "{}", json!({"kind":"stop","id":id}));
            result?;
            told?;
            store.runs(Some(id))
        }
        RequestBody::Fork { name, at } => store.fork(&name, Some(at)),
        RequestBody::Preview {
            branch,
            action,
            args,
            at,
        } => store.preview(
            &branch,
            Call {
                channel: "web".into(),
                action,
                args,
            },
            at,
        ),
        RequestBody::Call {
            branch,
            action,
            args,
            at,
        } => store.call(
            &branch,
            Call {
                channel: "web".into(),
                action,
                args,
            },
            Some(at),
        ),
        RequestBody::Resume { id, step, reply } => store.resume(id, step, reply),
        RequestBody::Replay { id } => store.replay_run(id),
        RequestBody::Branch { id, name, after } => store.fork_run(id, &name, Some(after), None),
        RequestBody::Apply { branch, proposals } => store.apply(&branch, &proposals),
    }
}

pub fn serve(store: Store, port: u16, container: bool, model_stdio: bool) -> Result<Value> {
    let fields = include_str!("player/fields.js");
    host(
        &include_str!("index.html").replace("/* fields */", fields),
        Some(store),
        port,
        container,
        model_stdio,
    )
}

pub fn serve_player(page: String, port: u16) -> Result<Value> {
    host(&page, None, port, false, false)
}

fn host(
    page: &str,
    mut store: Option<Store>,
    port: u16,
    container: bool,
    model_stdio: bool,
) -> Result<Value> {
    let bind = if container { "0.0.0.0" } else { "127.0.0.1" };
    let server = Server::http((bind, port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let port = server.server_addr().to_ip().unwrap().port();
    let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    eprintln!("Shrapnel is ready at http://127.0.0.1:{port}");
    for mut req in server.incoming_requests() {
        let local = req
            .headers()
            .iter()
            .any(|h| h.field.equiv("Host") && hosts.iter().any(|host| host == h.value.as_str()));
        let (code, mime, data) = if !local {
            (403, "text/plain", "Local host only".into())
        } else if req.method() == &Method::Get && req.url() == "/" {
            (200, "text/html", page.to_owned())
        } else if req.method() == &Method::Post
            && req.url() == "/api"
            && let Some(store) = &mut store
        {
            match api(&mut req, store, model_stdio) {
                Ok(result) => (200, "application/json", result.to_string()),
                Err(err) => (
                    400,
                    "application/json",
                    json!({"error":format!("{err:#}")}).to_string(),
                ),
            }
        } else {
            (404, "text/plain", "Not found".into())
        };
        let policy = if store.is_some() {
            "default-src 'none'; connect-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
        } else {
            "default-src 'none'; img-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline' 'wasm-unsafe-eval'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
        };
        let response = Response::from_string(data)
            .with_status_code(code)
            .with_header(
                Header::from_bytes("Content-Type", format!("{mime}; charset=utf-8")).unwrap(),
            )
            .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
            .with_header(Header::from_bytes("Content-Security-Policy", policy).unwrap());
        if let Err(e) = req.respond(response) {
            eprintln!("Response failed ({e})");
        }
    }
    Ok(Value::Null)
}
