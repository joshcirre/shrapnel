//! What `frag --help` prints. The commands for making an app come first, each
//! with an example, and all the others stand below them in groups. What a
//! command does is what its own help says.
use clap::Command;

/// In the order in which somebody who makes an app needs them.
const APP: &[(&str, &str)] = &[
    ("docs", "frag docs, frag docs undo"),
    ("check", "frag check app.shr"),
    (
        "look",
        "frag look app.shr 'fill Name: Ana' 'press Add a client'",
    ),
    ("test", "frag test app.shr"),
    ("hunt", "frag hunt app.shr"),
    (
        "desktop",
        "frag desktop --out Jobs.app --id com.example.jobs",
    ),
    ("serve", "frag serve --demo"),
    ("run", "frag run app.shr start Hedge"),
    ("pack", "frag pack --out jobs.html"),
];

/// A command that is in none of these comes last.
const GROUPS: &[(&str, &str)] = &[
    (
        "When people use it",
        "keys upgrade versions revert rollout customize report reproduce",
    ),
    (
        "What is saved",
        "state history verify-session compare record restore snapshot",
    ),
    ("What a program does", "query blast tools play call"),
    (
        "Let an agent work in it",
        "trial agent fork diff plan why apply",
    ),
    (
        "Work that waits for an answer",
        "runs resume drive replay fork-run checkpoint save-run recover playback capture export-files",
    ),
    ("On the web", "page site worker"),
    ("Frag itself", "new doctor version boom demo search dev"),
];

const LAST: &str = "Other commands";

/// The help of the whole program, for `help_template`.
pub fn template(frag: &Command) -> String {
    let mut said = "{about}\n\n{usage-heading} {usage}\n\n\
        To make an app, read `frag docs` first. It is one page, and most apps need no other.\n\n\
        Make an app\n"
        .to_owned();
    for (name, example) in APP {
        let line = frag.find_subcommand(name).map(line).unwrap_or_default();
        said += &format!("{line}{:18}{example}\n", "");
    }
    let known = |name: &str| {
        APP.iter().any(|(known, _)| *known == name)
            || GROUPS
                .iter()
                .any(|(_, names)| names.split(' ').any(|known| known == name))
    };
    let others = frag.get_subcommands().map(Command::get_name);
    let others: Vec<_> = others.filter(|name| !known(name)).collect();
    let others = others.join(" ");
    for (title, names) in GROUPS.iter().chain([&(LAST, others.as_str())]) {
        // Not every build has every command.
        let commands = names
            .split(' ')
            .filter_map(|name| frag.find_subcommand(name));
        let lines: String = commands.map(line).collect();
        if !lines.is_empty() {
            said += &format!("\n{title}\n{lines}");
        }
    }
    said + "\nOptions\n{options}\n\n`frag COMMAND --help` has the options of a command."
}

fn line(command: &Command) -> String {
    let about = command.get_about().map(ToString::to_string);
    let also: Vec<_> = command.get_visible_aliases().collect();
    let also = match also.is_empty() {
        true => String::new(),
        false => format!(" [alias: {}]", also.join(", ")),
    };
    format!(
        "  {:14}  {}{also}\n",
        command.get_name(),
        about.unwrap_or_default()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn the_help_has_every_command_once() {
        let mut frag = crate::Cli::command();
        let help = template(&frag);
        frag.build();
        for command in frag.get_subcommands_mut() {
            let name = command.get_name().to_owned();
            if name == "help" {
                continue;
            }
            assert_eq!(help.matches(&format!("\n  {name} ")).count(), 1, "{name}");
            // Whoever wants to know more types this.
            let own = command.render_long_help().to_string();
            let about = command.get_about().unwrap().to_string();
            assert!(help.contains(&about), "{name}");
            assert!(own.contains(&about), "{name}\n{own}");
            for alias in command.get_visible_aliases() {
                assert!(own.contains(alias), "{name}\n{own}");
            }
        }
        // Each one that is named here is there, unless only another build has it.
        let groups = GROUPS.iter().flat_map(|(_, names)| names.split(' '));
        for name in APP.iter().map(|(name, _)| *name).chain(groups) {
            assert!(
                name == "snapshot" || frag.find_subcommand(name).is_some(),
                "{name}"
            );
        }
    }

    /// Others add a command without a group, and it must not get lost.
    #[test]
    fn a_command_without_a_group_comes_last() {
        let frag = crate::Cli::command().subcommand(Command::new("juggle").about("Three at once"));
        let help = template(&frag);
        assert!(help.contains("\nOther commands\n  juggle          Three at once\n\nOptions\n"));
        assert!(!template(&crate::Cli::command()).contains(LAST));
    }

    #[test]
    fn each_example_is_a_command_that_works() {
        for (name, examples) in APP {
            for example in examples.split(", ") {
                let mut words = vec![];
                for (at, part) in example.split('\'').enumerate() {
                    match at % 2 {
                        0 => words.extend(part.split_whitespace()),
                        _ => words.push(part),
                    }
                }
                let found = crate::Cli::command().try_get_matches_from(words);
                let found = found.unwrap_or_else(|error| panic!("{example}\n{error}"));
                assert_eq!(found.subcommand_name(), Some(*name));
            }
        }
    }
}
