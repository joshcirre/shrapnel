//! The members of a shared app, each with a key of their own. The keys are in a
//! file that only its owner can read, and nothing here prints one.
use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::room::Access;
use std::{fs, io::Write, path::Path, path::PathBuf};

#[derive(Args)]
pub struct Options {
    /// People who can use the whole app. Without any name, it makes Lead,
    /// Junior and Viewer
    names: Vec<String>,
    /// The file with everybody's keys
    #[arg(long, value_name = "FILE", default_value = ".shrapnel/members.json")]
    out: PathBuf,
    /// An agent. What it does waits until a person approves it
    #[arg(long, value_name = "NAME")]
    agent: Vec<String>,
    /// Somebody who only looks, or a screen on the wall
    #[arg(long, value_name = "NAME")]
    observer: Vec<String>,
    /// A keypad, a sensor or a script. It has no page, and only calls what has
    /// `pub(http)`
    #[arg(long, value_name = "NAME")]
    device: Vec<String>,
    /// Add these names to the file, and keep everybody who is in it
    #[arg(long)]
    add: bool,
    /// Take somebody out of the file. Then their key does nothing anymore
    #[arg(long, value_name = "NAME")]
    remove: Vec<String>,
    /// Write a personal link for each to a file next to it. The address is how
    /// they open the app, such as http://192.168.1.20:7420
    #[arg(long, value_name = "ADDRESS")]
    links: Option<String>,
    /// Let the first person download what everybody entered
    #[arg(long)]
    with_export: bool,
}

/// Five bits a letter, without the ones that look alike, for whoever types it.
fn random() -> Result<String> {
    const LETTERS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let mut bytes = [0u8; 28];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("OS randomness unavailable."))?;
    let letters = bytes.map(|byte| char::from(LETTERS[usize::from(byte % 32)]));
    let groups = letters.chunks(4).map(|group| group.iter().collect());
    Ok(groups.collect::<Vec<String>>().join("-"))
}

/// Where people open it, without anything behind the name.
fn address(text: &str) -> Result<&str> {
    let text = text.trim_end_matches('/');
    let host = ["http://", "https://"]
        .iter()
        .find_map(|start| text.strip_prefix(start));
    ensure!(
        host.is_some_and(|host| !host.is_empty()
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-:[]".contains(&c))),
        "Write the address as others open it, such as http://192.168.1.20:7420 or https://desk.example.org."
    );
    Ok(text)
}

/// The file as it is, and who may do what by it.
pub fn read(file: &Path) -> Result<(String, Access)> {
    let shown = file.display();
    let text = match fs::read_to_string(file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("There is no {shown}. `frag keys --out {shown} Ana Ben` makes it.")
        }
        text => text.with_context(|| format!("Could not read {shown}"))?,
    };
    let access = Access::keyed(&text).with_context(|| format!("{shown} can't be used"))?;
    Ok((text, access))
}

fn name_of(member: &Value) -> &str {
    member["id"].as_str().unwrap_or_default()
}

/// As somebody would type it in a terminal.
pub fn typed(name: &str) -> String {
    match name.contains(' ') {
        true => format!("\"{name}\""),
        false => name.into(),
    }
}

/// Where it really is, and the folder of that.
fn placed(file: &Path) -> (PathBuf, PathBuf) {
    let file = fs::canonicalize(file).unwrap_or(file.into());
    let folder = file.parent().filter(|it| !it.as_os_str().is_empty());
    let folder = folder.unwrap_or(Path::new(".")).into();
    (file, folder)
}

/// Replaces it in one go, so that a host never reads half of it.
fn replace(file: &Path, text: &str) -> Result<()> {
    let (file, folder) = placed(file);
    let mut next = tempfile::NamedTempFile::new_in(folder)?;
    next.write_all(text.as_bytes())?;
    next.as_file().sync_all()?;
    next.persist(file)?;
    Ok(())
}

fn create(file: &Path, text: &str) -> Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut made = options.open(file).with_context(|| {
        format!(
            "Could not make {}. If it is there already, --add adds people to it",
            file.display()
        )
    })?;
    made.write_all(text.as_bytes())?;
    made.sync_all()?;
    Ok(())
}

/// The address in the links that were made before.
fn address_in(list: &Path) -> Option<String> {
    let text = fs::read_to_string(list).ok()?;
    let (found, _) = text.split_once("/#key=")?;
    Some(found.lines().last()?.to_owned())
}

/// Whoever has a link is that person, so each of them gets only their own. A
/// device has no page to open, and sends its key along.
fn links(members: &[Value], address: &str) -> String {
    let mut text = String::from(
        "Give each person only their own link. Whoever opens it is signed in as that person.\n",
    );
    for member in members {
        let (name, key) = (name_of(member), member["key"].as_str().unwrap_or_default());
        if member["role"] == "device" {
            text += &format!(
                "\n{name}, a device that calls {address}/call/\nAuthorization: Bearer {key}\n"
            );
            continue;
        }
        let key = key.bytes().map(|c| match c {
            b'-' | b'.' | b'_' | b'~' => char::from(c).to_string(),
            c if c.is_ascii_alphanumeric() => char::from(c).to_string(),
            c => format!("%{c:02X}"),
        });
        let key = key.collect::<String>();
        text += &format!("\n{name}\n{address}/#key={key}\n");
    }
    text
}

pub fn run(options: Options) -> Result<Value> {
    let mut address = match &options.links {
        Some(given) => Some(address(given)?.to_owned()),
        None => None,
    };
    let file = &options.out;
    let list = file.with_extension("links.txt");
    let shown = file.display();
    let Options {
        names,
        agent,
        observer,
        device,
        remove,
        add,
        ..
    } = &options;
    let named = |names: &[String], role: &'static str| -> Vec<(String, &'static str)> {
        names.iter().map(|name| (name.clone(), role)).collect()
    };
    let mut new = named(names, "reviewer");
    new.extend(named(agent, "agent"));
    new.extend(named(observer, "observer"));
    new.extend(named(device, "device"));
    let changes = *add || !remove.is_empty();
    ensure!(
        !new.is_empty() || !add,
        "Name who to add, such as: frag keys --out {shown} --add Ana"
    );
    ensure!(
        new.is_empty() || *add || remove.is_empty(),
        "Write --add as well to add {name}, or --remove {name} to take them out too.",
        name = typed(&new[0].0)
    );
    // Two can add somebody at the same moment, and both have to stay. The file
    // itself is another one each time.
    let folder = fs::File::open(placed(file).1);
    if let Ok(folder) = &folder {
        let _ = folder.lock();
    }
    let known = file.try_exists()?;
    let mut members: Vec<Value> = if changes || known && new.is_empty() && address.is_some() {
        let (text, _) = read(file)?;
        serde_json::from_str(&text)?
    } else {
        ensure!(
            !known,
            "{shown} is there already. Write --add to add people to it, or choose another file with --out."
        );
        if new.is_empty() {
            new = [
                ("Lead", "reviewer"),
                ("Junior", "agent"),
                ("Viewer", "observer"),
            ]
            .map(|(name, role)| (name.into(), role))
            .into();
        }
        vec![]
    };
    let same = |member: &Value, name: &str| name_of(member).to_lowercase() == name.to_lowercase();
    for name in remove {
        let Some(at) = members.iter().position(|member| same(member, name)) else {
            let all: Vec<_> = members.iter().map(name_of).collect();
            bail!(
                "Nobody in {shown} is called {name}. It has {}.",
                all.join(", ")
            );
        };
        members.remove(at);
    }
    for (at, (name, role)) in new.iter().enumerate() {
        ensure!(
            !members.iter().any(|member| same(member, name)),
            "{name} is in {shown} already. For another key, write --remove {typed} --add {typed}.",
            typed = typed(name)
        );
        let mut member = json!({"id":name,"role":role,"key":random()?});
        if options.with_export && at == 0 {
            member["can_export"] = json!(true);
        }
        members.push(member);
    }
    // People put this in single quotes, for a shell or a file with settings.
    let text = serde_json::to_string(&members)?.replace('\'', "\\u0027") + "\n";
    Access::keyed(&text)?;
    if changes {
        replace(file, &text)?;
        // The list of links goes along, or it has people who left.
        address = address.or_else(|| address_in(&list));
    } else if !known {
        create(file, &text)?;
    }
    let all: Vec<_> = members.iter().map(name_of).collect();
    let mut told = json!({"file":file,"members":all,
        "warning":"Keep this file private. Start with `frag serve --members FILE`. It notices when the file changes."});
    if let Some(address) = address {
        replace(&list, &links(&members, &address))?;
        told["links"] = json!(list);
        told["warning"] = json!(
            "Keep both files private. Give each person only their own link. Whoever opens it is signed in as that person."
        );
    }
    Ok(told)
}
