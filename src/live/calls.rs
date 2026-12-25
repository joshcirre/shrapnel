//! `/call/NAME`, for devices and scripts. What an action takes stands in the
//! address, in a form or in JSON, and the answer has nothing but the words and
//! the value.
use super::*;
use serde_json::{Map, from_slice};
use shrapnel::{
    language::Program,
    room::{EXTRA, Request as Input, Through, instead},
    runtime::{Clock, Row},
};

/// What somebody sent, before anybody knows which types it should have.
struct Sent {
    name: String,
    /// It can only ask, because the address of a page shouldn't change anything.
    get: bool,
    address: Vec<(String, String)>,
    form: Vec<(String, String)>,
    json: Map<String, Value>,
    /// Whoever sends the same one again gets the same answer.
    id: Option<String>,
    /// It comes from a service that sends the same to everybody.
    extra: bool,
}

fn hex(pair: Option<&[u8]>) -> Option<u8> {
    let pair = pair.filter(|pair| pair.iter().all(u8::is_ascii_hexdigit))?;
    u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()
}

/// One word of an address or a form, as it was before somebody put it there.
fn decoded(word: &str) -> Option<String> {
    let bytes = word.as_bytes();
    let (mut text, mut at) = (vec![], 0);
    while let Some(byte) = bytes.get(at) {
        at += 1;
        text.push(match byte {
            b'+' => b' ',
            b'%' => {
                at += 2;
                hex(bytes.get(at - 2..at))?
            }
            byte => *byte,
        });
    }
    String::from_utf8(text).ok()
}

fn words(text: &str) -> Option<Vec<(String, String)>> {
    let parts = text.split('&').filter(|part| !part.is_empty());
    let parts = parts.map(|part| {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        Some((decoded(name)?, decoded(value)?))
    });
    parts.collect()
}

fn bad(message: &str) -> Reply {
    Reply::error(400, "bad_call", message)
}

fn read(name: &str, get: bool, query: &str, kind: &str, body: &[u8]) -> Result<Sent, Reply> {
    let odd = || bad("These words can't be read. Encode them as in `code=1234&name=Jo+B`.");
    let mut sent = Sent {
        name: decoded(name).ok_or_else(odd)?,
        get,
        address: words(query).ok_or_else(odd)?,
        form: vec![],
        json: Map::new(),
        id: None,
        extra: false,
    };
    if body.is_empty() {
        return Ok(sent);
    }
    match kind {
        "application/x-www-form-urlencoded" => {
            let text = std::str::from_utf8(body).ok();
            sent.form = text.and_then(words).ok_or_else(odd)?;
        }
        "application/json" => {
            let odd = |_| bad("Send what it takes as a JSON object, as in `{\"code\":\"1234\"}`.");
            sent.json = from_slice(body).map_err(odd)?;
        }
        _ => {
            return Err(Reply::error(
                415,
                "content_type",
                "Say that it is JSON, with `Content-Type: application/json`, or send it as a form or in the address.",
            ));
        }
    }
    Ok(sent)
}

impl Sent {
    /// A word that is about the request, unless the action takes one like that.
    fn own(&mut self, program: &Program, key: &str) -> Option<String> {
        let params = program.takes(Through::Http, &self.name);
        if params.is_some_and(|params| params.iter().any(|(name, _)| name == key)) {
            return None;
        }
        let take = |words: &mut Vec<(String, String)>| {
            let at = words.iter().position(|(name, _)| name == key);
            at.map(|at| words.remove(at).1)
        };
        let address = take(&mut self.address);
        // Whatever else such a service sends means something of its own.
        if self.extra {
            return address;
        }
        let form = take(&mut self.form);
        let json = self.json.remove(key).and_then(|value| match value {
            Value::Null => None,
            Value::String(word) => Some(word),
            other => Some(other.to_string()),
        });
        address.or(form).or(json)
    }

    /// The same as the session protocol has it.
    fn request(mut self, program: &Program, clock: &Clock) -> Result<Input, Reply> {
        let extra = ("extra".into(), "ignore".into());
        self.extra = self.address.contains(&extra) && self.own(program, "extra").is_some();
        self.own(program, "key");
        let id = self.own(program, "id").or(self.id.take());
        let params = program.callable_as(Through::Http, &self.name);
        let params = params.map_err(Reply::problem)?;
        if self.get && program.actions.contains_key(&self.name) {
            let message = format!("{} changes something, so send it with POST.", self.name);
            return Err(Reply::error(405, "send_post", &message));
        }
        let mut args: Row = self.json.into_iter().collect();
        for (name, word) in self.address.into_iter().chain(self.form) {
            let kind = params.iter().find(|(param, _)| *param == name);
            let value = match kind {
                // It hears what there is instead.
                None => word.into(),
                Some((_, kind)) => {
                    let value = program.read(kind, &word, clock);
                    let expects = program.expects(kind);
                    let word = Value::from(word);
                    value
                        .ok_or_else(|| bad(&format!("{name} {expects}{}.", instead(kind, &word))))?
                }
            };
            match (args.get_mut(&name), value) {
                // `tag=a&tag=b`
                (Some(Value::Array(all)), Value::Array(more)) => all.extend(more),
                (Some(_), _) if kind.is_some() => {
                    return Err(bad(&format!("{name} is there twice.")));
                }
                (_, value) => {
                    args.insert(name, value);
                }
            }
        }
        let args = program.complete(&self.name, params, args, self.extra);
        let args = args.map_err(|error| {
            let mut reply = Reply::problem(error);
            if reply.body["code"] == EXTRA {
                let error = reply.body["error"].as_str().unwrap_or_default();
                let error = format!(
                    "{error} If whoever sends it can't leave that out, add `extra=ignore` to the address."
                );
                reply.body["error"] = error.into();
            }
            reply
        })?;
        Ok(Input::Call {
            room: "main".into(),
            action: self.name,
            args,
            id,
            through: Through::Http,
        })
    }
}

impl Host {
    /// Its key can be in the address, because some devices send nothing else.
    fn caller(access: &Access, headers: &HeaderMap, query: &str) -> Option<Actor> {
        if let Some(authorization) = header(headers, "authorization") {
            return access.authenticate(authorization);
        }
        let words = words(query)?;
        let (_, key) = words.into_iter().find(|(name, _)| name == "key")?;
        access.authenticate(&format!("Bearer {key}"))
    }

    async fn call(self: Arc<Self>, name: &str, request: Request) -> Result<(Reply, String)> {
        let failed = |reply| Ok((reply, String::new()));
        let headers = request.headers();
        let query = request.uri().query().unwrap_or_default().to_owned();
        let access = self.access();
        let Some(actor) = Self::caller(&access, headers, &query) else {
            let message = match access.demo() {
                true => "Send `Authorization: Demo device`, as long as this runs with --demo.",
                false => "Send the key of a member, as `Authorization: Bearer KEY` or `?key=KEY`.",
            };
            return failed(Reply::error(401, "unauthorized", message));
        };
        let get = request.method() == Method::GET;
        let kind = header(headers, "content-type").unwrap_or_default();
        let kind = kind.split(';').next().unwrap_or_default().trim();
        let kind = kind.to_ascii_lowercase();
        let id = header(headers, "idempotency-key").map(str::to_owned);
        let body = match self.body(request).await {
            Ok(body) => body,
            Err(reply) => return failed(reply),
        };
        let mut sent = match read(name, get, &query, &kind, &body) {
            Ok(sent) => sent,
            Err(reply) => return failed(reply),
        };
        sent.id = id;
        let clock = self.clock(None)?;
        let name = sent.name.clone();
        tokio::task::spawn_blocking(move || {
            let mut session = self.locked()?;
            let input = match sent.request(session.program(), &clock) {
                Ok(input) => input,
                Err(reply) => return failed(reply),
            };
            let reply = self.dispatch(&mut session, (&access, &actor), input, clock)?;
            let said = reply.body["said"].as_array().into_iter().flatten();
            let said: Vec<_> = said
                .filter_map(|it| Some(it.as_str()?.to_owned()))
                .collect();
            let gives = reply.body.get("gives");
            let text = session.program().told(&name, &said, gives);
            Ok((reply, text))
        })
        .await?
    }

    /// The answer in JSON, or only the words for whoever wants plain text.
    pub(super) async fn answer(self: Arc<Self>, name: &str, request: Request) -> Response {
        let accept = header(request.headers(), "accept").unwrap_or_default();
        let plain = accept.trim_start().starts_with("text/plain");
        let answer = self.call(name, request).await;
        let (reply, text) = answer.unwrap_or_else(|_| (gone(), String::new()));
        let mut body = reply.body;
        if reply.status == 200 {
            if plain {
                return response(200, "text/plain", text);
            }
            let mut answer = json!({"ok":true,"said":body["said"].take()});
            if let Some(gives) = body.get_mut("gives") {
                answer["gives"] = gives.take();
            }
            return response(200, "application/json", answer.to_string());
        }
        let error = body["error"].take();
        if plain {
            let error = error.as_str().unwrap_or_default().to_owned();
            return response(reply.status, "text/plain", error);
        }
        let mut answer = json!({"ok":false,"error":error,"code":body["code"]});
        if let Some(number) = body.get_mut("attempt") {
            answer["attempt"] = number.take();
        }
        response(reply.status, "application/json", answer.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_an_address_come_out_as_they_were() {
        let read =
            |text| words(text).map(|words| words.into_iter().map(|it| it.1).collect::<Vec<_>>());
        assert_eq!(
            read("a=1&b=Jo+B%2B&c&d=%C3%A9").unwrap(),
            ["1", "Jo B+", "", "é"]
        );
        assert_eq!(words("").unwrap(), []);
        for odd in ["a=%", "a=%4", "a=%zz", "a=%ff", "a=%+1"] {
            assert_eq!(words(odd), None, "{odd}");
        }
    }
}
