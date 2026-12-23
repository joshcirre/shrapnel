//! Who gets a key, and what the file with them says.
#![cfg(feature = "native")]
use serde_json::Value;
use shrapnel::room::{Access, Role};
use std::{fs, path::Path, process::Command};

fn keys(cwd: &Path, args: &[&str]) -> (bool, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_frag"))
        .current_dir(cwd)
        .args(["keys", "--out", "members.json"])
        .args(args)
        .output()
        .unwrap();
    let text = [done.stdout, done.stderr].concat();
    (done.status.success(), String::from_utf8(text).unwrap())
}

fn list(cwd: &Path) -> Vec<Value> {
    serde_json::from_str(&fs::read_to_string(cwd.join("members.json")).unwrap()).unwrap()
}

fn names(cwd: &Path) -> Vec<String> {
    let list = list(cwd).into_iter();
    list.map(|member| member["id"].as_str().unwrap().into())
        .collect()
}

#[test]
fn everybody_gets_a_key_and_can_join_or_leave_later() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let all = ["Ana", "Zoë van der Berg", "--agent", "Helper", "--observer"];
    let (made, told) = keys(cwd, &[&all[..], &["Screen in the hall"]].concat());
    assert!(made, "{told}");
    let first = list(cwd);
    let access = Access::keyed(&serde_json::to_string(&first).unwrap()).unwrap();
    let roles = [Role::Reviewer, Role::Reviewer, Role::Agent, Role::Observer];
    for (member, role) in first.iter().zip(roles) {
        let key = member["key"].as_str().unwrap();
        assert!(!told.contains(key));
        let actor = access.authenticate(&format!("Bearer {key}")).unwrap();
        assert_eq!((&member["id"], role), (&actor.id.into(), actor.role));
    }
    assert_eq!(names(cwd)[1], "Zoë van der Berg");

    // Nobody loses their key because somebody else comes.
    let (made, told) = keys(cwd, &["--add", "Tim O'Neil"]);
    assert!(made, "{told}");
    assert_eq!(list(cwd)[..4], first[..]);
    // The docs put this in single quotes.
    let text = fs::read_to_string(cwd.join("members.json")).unwrap();
    assert!(!text.contains('\'') && text.lines().count() == 1);
    assert_eq!(names(cwd)[4], "Tim O'Neil");

    // Somebody who lost it gets another one.
    let (made, told) = keys(cwd, &["--remove", "ana", "--add", "Ana"]);
    assert!(made, "{told}");
    let again = list(cwd);
    let of = |list: &[Value]| {
        let found = list.iter().find(|member| member["id"] == "Ana");
        found.unwrap()["key"].clone()
    };
    assert_ne!(of(&first), of(&again));
    assert_eq!(again.len(), 5);
}

#[test]
fn a_mistake_in_the_names_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let long = "x".repeat(61);
    for (args, reason) in [
        (
            &["--add", "Ana"][..],
            "There is no members.json. `frag keys --out members.json Ana Ben` makes it.",
        ),
        (
            &["--agent", "Bot"],
            "At least one member has to be a reviewer",
        ),
        (
            &["Ana", " Ben"],
            "1 to 60 letters, without a space at either end",
        ),
        (&["Ana", "Ben\n"], "1 to 60 letters"),
        (&[&long], "1 to 60 letters"),
        (&["Ana", "ANA"], "ANA is in members.json already."),
        (
            &["Ana", "--links", "192.168.1.20"],
            "Write the address as others open it",
        ),
        (
            &["Ana", "--links", "http://a@b"],
            "Write the address as others open it",
        ),
    ] {
        let (made, told) = keys(cwd, args);
        assert!(!made && told.contains(reason), "{args:?}: {told}");
        assert!(!cwd.join("members.json").exists());
    }
    assert!(keys(cwd, &["Ana", "--agent", "Bot"]).0);
    let before = list(cwd);
    for (args, reason) in [
        (&["Ben"][..], "Write --add to add people to it"),
        (&["--add"], "Name who to add"),
        (&["--add", "ana"], "write --remove ana --add ana."),
        (
            &["--remove", "Ben"],
            "Nobody in members.json is called Ben. It has Ana, Bot.",
        ),
        (
            &["--remove", "Ana"],
            "At least one member has to be a reviewer",
        ),
        (
            &["--remove", "Bot", "Ben"],
            "Write --add as well to add Ben, or --remove Ben to take them out too.",
        ),
    ] {
        let (made, told) = keys(cwd, args);
        assert!(!made && told.contains(reason), "{args:?}: {told}");
        assert_eq!(list(cwd), before, "{args:?}");
    }
}

#[test]
fn two_who_add_somebody_at_once_lose_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    assert!(keys(cwd, &["Ana", "--links", "http://192.168.1.20:7420"]).0);
    std::thread::scope(|scope| {
        for at in 0..12 {
            scope.spawn(move || {
                let (made, told) = keys(cwd, &["--add", &format!("Guest {at}")]);
                assert!(made, "{told}");
            });
        }
    });
    let mut all = names(cwd);
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 13, "{all:?}");
    let links = fs::read_to_string(cwd.join("members.links.txt")).unwrap();
    assert_eq!(links.matches("/#key=").count(), 13);
}

#[test]
fn a_list_of_links_is_private_and_goes_along_with_the_members() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let (made, told) = keys(cwd, &["Ana", "Ben"]);
    assert!(made, "{told}");
    // Somebody can also write a key of their own, with signs in it.
    let own = r#"[{"id":"Ana","role":"reviewer","key":"0123456789-0123456789-0123456789-+&#%"},
        {"id":"Ben","role":"reviewer","key":"ben-0123456789-0123456789-0123456789"}]"#;
    fs::write(cwd.join("members.json"), own).unwrap();
    let before = list(cwd);
    let (made, told) = keys(cwd, &["--links", "http://192.168.1.20:7420/"]);
    assert!(made, "{told}");
    assert_eq!(list(cwd), before);
    let file = cwd.join("members.links.txt");
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains(
            "\nAna\nhttp://192.168.1.20:7420/#key=0123456789-0123456789-0123456789-%2B%26%23%25\n"
        ),
        "{text}"
    );
    assert!(!told.contains("0123456789"));
    // A device has no page to open, so it gets no link.
    assert!(keys(cwd, &["--add", "--device", "Keypad", "--observer", "Hall"]).0);
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(list(cwd)[3]["role"], "device");
    let key = list(cwd)[3]["key"].as_str().unwrap().to_owned();
    let told = format!(
        "\nKeypad, a device that calls http://192.168.1.20:7420/call/\nAuthorization: Bearer {key}\n"
    );
    assert!(text.contains(&told), "{text}");
    assert_eq!(text.matches("/#key=").count(), 3);
    assert!(keys(cwd, &["--remove", "Keypad", "--remove", "Hall"]).0);
    // Whoever left isn't in it, and whoever came is.
    assert!(keys(cwd, &["--remove", "Ben", "--add", "Carla"]).0);
    let text = fs::read_to_string(&file).unwrap();
    assert!(!text.contains("Ben") && text.contains("\nCarla\nhttp://192.168.1.20:7420/#key="));
    #[cfg(unix)]
    for file in ["members.json", "members.links.txt"] {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(cwd.join(file)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{file}");
    }
}
