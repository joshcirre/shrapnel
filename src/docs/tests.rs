use super::*;

/// The page and the heading that an answer comes from.
fn place(answer: &str) -> String {
    let from = answer.split_once("From docs/");
    let Some((page, rest)) = from.and_then(|(_, from)| from.split_once(".md\n\n")) else {
        return format!("nowhere: {}", answer.lines().next().unwrap_or_default());
    };
    let name = rest.lines().next().unwrap_or_default();
    format!("{page}: {}", name.trim_start_matches('#').trim())
}

fn with<T>(look: impl FnOnce(&Guides) -> T) -> T {
    let frag = crate::Cli::command();
    look(&Guides::new(&frag))
}

#[test]
fn a_word_leads_to_the_part_about_it() {
    with(|guides| {
        let mut wrong = vec![];
        for line in include_str!("asked.txt").lines() {
            let Some((asked, wanted)) = line.split_once(" => ") else {
                assert!(line.is_empty() || line.starts_with("//"), "{line}");
                continue;
            };
            let (answer, found) = guides.answer(asked);
            let (wanted, says) = wanted.split_once(" | ").unwrap_or((wanted, ""));
            let got = place(&answer);
            if !found || got != wanted || !answer.contains(says) {
                let first = answer.lines().next().unwrap_or_default();
                wrong.push(format!(
                    "{asked}\n  wanted {wanted} {says}\n  got    {got}: {first}"
                ));
            }
        }
        assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
    });
}

/// What is printed under `More` leads to that part.
#[test]
fn every_part_can_be_asked_for() {
    with(|guides| {
        for (at, part) in guides.parts.iter().enumerate() {
            let command = guides.command(at);
            let asked = command.strip_prefix("frag docs \"").unwrap();
            let asked = asked.strip_suffix('"').unwrap().replace("\\\"", "\"");
            let (answer, found) = guides.answer(&asked);
            assert!(found, "{command}");
            assert_eq!(
                place(&answer),
                format!("{}: {}", part.page, plain(part.name)),
                "{command}"
            );
        }
    });
}

#[test]
fn every_entry_leads_to_parts_that_are_there() {
    with(|guides| {
        let entries = WORDS.split("\n\n").map(|entry| {
            let lines = entry.lines().filter(|line| !line.starts_with("//"));
            lines.collect::<Vec<_>>()
        });
        let entries: Vec<_> = entries.filter(|lines| !lines.is_empty()).collect();
        assert_eq!(entries.len(), guides.entries.len());
        let mut known = BTreeSet::new();
        for (lines, entry) in entries.iter().zip(&guides.entries) {
            let places = lines.iter().filter(|line| line.starts_with("> "));
            assert!(!entry.parts.is_empty(), "{}", lines[0]);
            assert_eq!(
                places.count(),
                entry.parts.len(),
                "A page or a heading of `{}` has another name now. Change it in src/docs/words.txt.",
                lines.join("\n")
            );
            for name in &entry.names {
                assert!(
                    known.insert(*name),
                    "`{name}` is in src/docs/words.txt twice"
                );
            }
            for (at, about) in &entry.parts {
                let part = &guides.parts[*at];
                for word in about {
                    assert!(part.words.contains_key(word), "{word} in {}", part.name);
                }
            }
        }
    });
}

/// An answer is short, also about something with many lines.
#[test]
fn an_answer_is_never_long() {
    with(|guides| {
        let mut all: Vec<_> = guides
            .entries
            .iter()
            .flat_map(|entry| entry.names.clone())
            .collect();
        all.extend(guides.parts.iter().map(|part| part.name));
        let mut sizes = vec![];
        for asked in all {
            let (answer, found) = guides.answer(asked);
            assert!(found, "{asked}");
            assert!(answer.len() < MOST + 2000, "{asked} {}", answer.len());
            assert!(
                !answer.contains("](") || answer.contains("](http"),
                "{asked}\n{answer}"
            );
            sizes.push(answer.len());
        }
        sizes.sort();
        eprintln!(
            "{} answers, in the middle {} and at most {}",
            sizes.len(),
            sizes[sizes.len() / 2],
            sizes[sizes.len() - 1]
        );
    });
}

/// Each page is in the program, and the map has it in the same order.
#[test]
fn the_map_has_every_page() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let files = files.filter_map(|name| Some(name.strip_suffix(".md")?.to_owned()));
    let known: BTreeSet<_> = PAGES.iter().map(|(page, _)| (*page).to_owned()).collect();
    assert_eq!(
        files.collect::<BTreeSet<_>>(),
        known,
        "Add a new page to PAGES in src/docs.rs and to docs/README.md."
    );
    let map = page("README").unwrap();
    let rows = map.lines().filter(|line| line.starts_with("| ["));
    let linked: Vec<_> = rows
        .flat_map(|row| row.split("](").skip(1))
        .filter_map(|rest| rest.split_once(".md)"))
        .map(|(page, _)| page)
        .collect();
    let pages: Vec<_> = PAGES[1..].iter().map(|(page, _)| *page).collect();
    assert_eq!(
        linked, pages,
        "docs/README.md has the pages in the order of PAGES."
    );
}

/// It is read before the first line of every app, so it stays short.
#[test]
fn the_first_page_is_short() {
    let letters = start().chars().count();
    assert!(letters <= 14_000, "docs/start.md has {letters} letters");
}

/// Wherever a page or a message says `frag docs WORD`, that word leads there.
#[test]
fn what_we_tell_people_to_ask_has_an_answer() {
    fn files(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            match path.extension().and_then(|kind| kind.to_str()) {
                _ if path.is_dir() => files(&path, found),
                Some("rs" | "md" | "txt") => found.push(path),
                _ => {}
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // A container has only the folders.
    let mut found = vec![root.join("README.md"), root.join("CONTRIBUTING.md")];
    found.retain(|file| file.exists());
    files(&root.join("docs"), &mut found);
    files(&root.join("src"), &mut found);
    found.retain(|file| !file.starts_with(root.join("src/docs")) || file.ends_with("words.txt"));
    let mut asked = BTreeSet::new();
    for file in found {
        let text = std::fs::read_to_string(&file).unwrap();
        for (_, rest) in text
            .match_indices("frag docs ")
            .map(|(at, it)| (at, &text[at + it.len()..]))
        {
            // A few words stand between quotes, and in Rust each quote has a stroke before it.
            let rest = rest.replace("\\\"", "\"");
            let word = match rest.strip_prefix('"') {
                Some(phrase) => phrase.split('"').next(),
                None => rest
                    .split(|c: char| !(c.is_alphanumeric() || "_-.".contains(c)))
                    .next(),
            };
            asked.insert((
                word.unwrap_or_default().trim_end_matches('.').to_owned(),
                file.clone(),
            ));
        }
    }
    // This is how the pages explain the command.
    asked.retain(|(word, _)| !["", "WORD"].contains(&word.as_str()));
    assert!(asked.len() > 10, "{asked:?}");
    with(|guides| {
        for (word, file) in asked {
            let sure = word.ends_with(".md") || guides.knows(&word);
            assert!(
                sure,
                "`frag docs {word}` in {} needs an entry in src/docs/words.txt",
                file.display()
            );
            assert!(guides.answer(&word).1, "{word}");
        }
    });
}

/// Few messages need more than what they say, and those name a part that helps.
#[test]
fn an_error_can_say_where_the_rest_is() {
    let none = "In Jobs: job.day can be none. Check it first, as in `if job.day != none`.";
    let page = "A page can only read data and offer buttons or forms.";
    let budget = "Rendering Jobs: Instruction budget exhausted";
    let text = "Too much text, or too many items in lists. Keep them shorter, or do less at once.";
    let some = [
        (
            none.to_owned(),
            " `frag docs optional` has every way to check it.",
        ),
        (
            budget.to_owned(),
            ". `frag docs steps` says how to need fewer.",
        ),
        (
            format!("{budget}. It takes at least 9 steps:\n  9  line 7, `for`"),
            "\n`frag docs steps` says how to need fewer.",
        ),
        (
            text.to_owned(),
            " `frag docs steps` says how to need fewer.",
        ),
        (
            "Near `Foo`: Unknown type Foo".to_owned(),
            ". `frag docs types` lists them.",
        ),
        (
            format!("Unknown element carousel. {page}"),
            " `frag docs page` lists what can stand there.",
        ),
        (
            format!("Unknown element calendar. {page}"),
            " `frag docs calendar` says what to do.",
        ),
    ];
    for (error, wanted) in some {
        assert_eq!(more(&error).as_deref(), Some(wanted), "{error}");
        // Whoever pastes all of it gets there as well.
        let (_, word) = wanted.split_once("frag docs ").unwrap();
        let word = word.split('`').next().unwrap();
        with(|guides| {
            let (answer, _) = guides.answer(&format!("{error}{wanted}"));
            assert_eq!(place(&answer), place(&guides.answer(word).0), "{error}");
        });
    }
    for error in [
        "Unknown type Money. Numbers are whole. Store cents as an Int.",
        "Unknown value foo",
        "You have that client.",
    ] {
        assert_eq!(more(error), None);
    }
}
