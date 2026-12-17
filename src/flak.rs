//! Fault injection at the transport boundary. Exercise the same parser,
//! parity checks and replay as `recover`, without creating any files.
use crate::terminal::mark;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use shrapnel::recovery::{Checkpoint, MultipleShardLoss};

const REVIEW: &[u8] = include_bytes!("../examples/on-call/review.shrun");
const DIGEST: &str = "b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2";
const OMIT: usize = 3;

pub fn crash() -> Result<Checkpoint> {
    let original: Checkpoint = serde_json::from_slice(REVIEW)?;
    ensure!(original.digest == DIGEST, "Unexpected bundled review");
    original.without_block(OMIT)
}

pub fn boom(as_json: bool) -> Result<bool> {
    let report = crash()?.recover(Some(DIGEST), None)?.report;
    ensure!(
        report["repaired_block"] == OMIT
            && report["wait"]["provider"] == "approval"
            && report["committed"] == false,
        "Recovery did not stop at review"
    );
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        let workspace = report["workspace"].as_str().context("Missing workspace")?;
        let effect = report["wait"]["effect"]
            .as_str()
            .context("Missing review")?;
        println!("{}{workspace} · replaying a saved run", mark("🧨"));
        println!("{}Simulated crash · shard #{OMIT} missing", mark("💥"));
        println!("{}Rebuilt shard #{OMIT} · digest verified", mark("🧩"));
        println!(
            "{}{} replies reused · 0 model calls",
            mark("↳"),
            report["reused"]
        );
        println!("{}{effect} · waiting for you", mark("⏸️"));
    }
    Ok(true)
}

fn replay(copy: Value) -> Result<Value> {
    let checkpoint: Checkpoint = serde_json::from_value(copy)?;
    Ok(checkpoint.recover(Some(DIGEST), None)?.report)
}

pub fn run(as_json: bool) -> Result<bool> {
    let mut sample: Value = serde_json::from_slice(REVIEW)?;
    let mut expected = replay(sample.clone())?;
    ensure!(
        expected["verified"] == true
            && expected["committed"] == false
            && expected["repaired_block"].is_null()
            && expected["wait"]["provider"] == "approval",
        "The bundled run must be intact and awaiting approval"
    );
    let shards = sample["blocks"]
        .as_array_mut()
        .context("Missing data shards")?;
    let count = shards.len();
    shards.reverse();
    ensure!(
        replay(sample.clone())? == expected,
        "Reordering shards changed the run"
    );

    let (mut missing, mut damaged, mut refused) = (0, 0, 0);
    for i in 0..count {
        let mut copy = sample.clone();
        let mut shard = copy["blocks"].as_array_mut().unwrap().remove(i);
        let id = &shard["index"];
        expected["repaired_block"] = id.clone();
        ensure!(
            replay(copy.clone())? == expected,
            "Loss of shard #{id} changed the run"
        );
        missing += 1;

        // The first removal shifted all following positions down by one.
        for j in i..count - 1 {
            let mut pair = copy.clone();
            let other = pair["blocks"].as_array_mut().unwrap().remove(j);
            let error = replay(pair)
                .err()
                .context("Two lost shards must stop recovery")?;
            ensure!(
                error.is::<MultipleShardLoss>(),
                "Unexpected error losing #{id} and #{}: {error:#}",
                other["index"]
            );
            refused += 1;
        }

        // Keep the encoding and length valid to exercise the shard hash.
        let mut bytes = STANDARD.decode(shard["data"].as_str().context("Missing shard data")?)?;
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        shard["data"] = json!(STANDARD.encode(bytes));
        copy["blocks"].as_array_mut().unwrap().push(shard);
        ensure!(
            replay(copy)? == expected,
            "Damage to shard #{} changed the run",
            expected["repaired_block"]
        );
        damaged += 1;
    }
    let passed = 1 + missing + damaged + refused;
    if as_json {
        println!(
            "{}",
            json!({
                "suite": "Flak", "passed": passed,
                "counts": {"reversed": 1, "missing": missing, "damaged": damaged, "refused": refused},
                "waiting": expected["wait"]["effect"], "committed": expected["committed"]
            })
        );
    } else {
        println!(
            "{}Flak · testing {count} data shards and 1 parity shard",
            mark("💣")
        );
        println!("{}1 reversed recording restored", mark("✓"));
        println!("{}{missing} missing shards rebuilt", mark("✓"));
        println!("{}{damaged} damaged shards repaired", mark("✓"));
        println!("{}{refused} double losses safely refused", mark("✓"));
        println!("{}{passed} checks passed · 0 approvals granted", mark("✅"));
    }
    Ok(true)
}
