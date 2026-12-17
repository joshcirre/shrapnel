//! A deterministic fork of the public Junior check. The CLI has no live
//! provider here. Both branches must still be waiting for the reviewer.
use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use shrapnel::recovery::{Checkpoint, host::Request};
use std::path::PathBuf;

pub const PIN: &str = "2c545a36d027ca8dea5f531c514742ef7c80025a782d800ace5da315e1e792c9";

#[derive(Clone, Copy, ValueEnum)]
enum Alternative {
    /// Compare this commit with its parent
    Parent,
    /// Run the failing test separately
    Isolate,
}

#[derive(Args)]
pub struct Options {
    /// Choose a different diagnostic plan using the same evidence
    #[arg(long = "try", value_enum, default_value_t = Alternative::Parent)]
    alternative: Alternative,
    /// Save the alternate review in a new portable file
    #[arg(long, value_name = "FILE.shrun")]
    save: Option<PathBuf>,
    /// Print the result for an agent
    #[arg(long)]
    json: bool,
}

pub fn example() -> Result<Checkpoint> {
    Ok(serde_json::from_slice(include_bytes!(
        "../examples/junior-check/review.shrun"
    ))?)
}

pub fn test_recording() -> Result<String> {
    let replay = example()?.recover(Some(PIN), None)?.preview()?;
    let case = json!({"call": replay["call"], "answers":replay["answers"], "wait":replay["wait"]});
    Ok(serde_json::to_string_pretty(&case)? + "\n")
}

pub fn run(options: Options) -> Result<bool> {
    let checkpoint = example()?;
    let original = checkpoint.recover(Some(PIN), None)?.preview()?;
    let through = original["answers"]
        .as_array()
        .context("Expected observations")?
        .iter()
        .take_while(|entry| entry["request"]["provider"] == "read")
        .count();
    let pending = checkpoint.recover(Some(PIN), Some(through))?.report;
    ensure!(
        through == 2
            && pending["wait"]["effect"] == "Model.plan"
            && original["wait"]["provider"] == "approval",
        "Unexpected decision in the bundled check"
    );
    let choice = match options.alternative {
        Alternative::Parent => "CompareParent",
        Alternative::Isolate => "Isolate",
    };
    let fork = Request::Resume {
        checkpoint: Box::new(checkpoint),
        digest: PIN.into(),
        through: Some(through),
        request: serde_json::from_value(pending["wait"].clone())?,
        value: json!({"experiment":choice}),
    }
    .execute()?;
    let branch: Checkpoint = serde_json::from_value(fork["checkpoint"].clone())?;
    let reviewed = branch.recover(Some(&branch.digest), None)?.preview()?;
    ensure!(
        reviewed["wait"]["provider"] == "approval"
            && reviewed["wait"]["effect"] == original["wait"]["effect"]
            && reviewed["wait"]["args"]["experiment"] == choice
            && reviewed["call"] == original["call"]
            && (0..through).all(|i| reviewed["answers"][i] == original["answers"][i]),
        "The alternate plan changed the evidence or skipped review"
    );
    let saved = if let Some(path) = &options.save {
        ensure!(
            path.extension().is_some_and(|e| e == "shrun"),
            "Save to a new .shrun file"
        );
        Some(crate::transfer::write_checkpoint(&branch, path)?)
    } else {
        None
    };
    let before = &original["wait"]["args"];
    let after = &reviewed["wait"]["args"];
    if options.json {
        println!(
            "{}",
            json!({
                "original":before, "alternate":after, "original_digest":PIN, "digest":branch.digest,
                "reused_reads":through, "github_requests":0, "model_calls":0, "verified":true,
                "committed":false, "status":"awaiting_review", "saved":saved,
            })
        );
    } else {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        println!(
            "{}Junior stopped before review. You have the saved investigation.",
            crate::terminal::mark("🧨")
        );
        println!(
            "\n  {}  ·  GitHub check #{}",
            text(&before["target"]["repository"]),
            before["target"]["run"]
        );
        println!("  {}", text(&before["location"]));
        println!("\nJunior proposed\n  {}", text(&before["next"]));
        println!("\nYour alternative\n  {}", text(&after["next"]));
        println!("\nReused {through} saved observations. 0 GitHub requests. 0 model calls.");
        println!(
            "{}Both plans await review. No tests ran. The original is unchanged.",
            crate::terminal::mark("⏸️")
        );
        if let Some(path) = options.save {
            println!("\nSaved {path:?}\nCheckpoint SHA-256  {}", branch.digest);
        } else {
            let other = match options.alternative {
                Alternative::Parent => "isolate",
                Alternative::Isolate => "parent",
            };
            println!(
                "\nTry another plan and keep a copy\n  frag demo --try {other} --save review.shrun"
            );
        }
        println!("\nEdit the fuse\n  frag new investigation --template agent");
    }
    Ok(true)
}
