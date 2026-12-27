# Change an app people are already using

You changed a rule. Before it ships, `upgrade` replays everything that already happened on the new program and lists what would turn out differently. Then it can move the live session to the new program and keep its history.

Stop the host first. Then preview the change.

```sh
frag --app new.shr upgrade live.sqlite
```

The preview writes nothing. Here Lee refunded Mina $40, and later Sam refunded her again. The new rule stops the second one.

```text
Replayed 3 decisions and 0 refused attempts.

Would turn out differently
  step 3    Sam's refund(dollars: 40, order: 1)
           would be refused: That is more than Mina paid.

The same decisions from the start, on the new program
  main: Refunded 100 → 60, orders #1 refunded 80 → 40, 1 decision refused

Changed, but this history never tried it
  draft request, line 25: require o.refunded + dollars <= o.paid else "That is more than {o.buyer} paid."
           never ran
  To look for a case, use `hunt live.sqlite` with the same --app.
```

If the new program has an [`always`](syntax.md#a-rule-that-always-holds) that the current rows or the replayed ones break, that is listed too, as `broken_invariants` in the JSON.

If that is what you meant to change, run the same command with the code it printed.

```sh
frag --app new.shr upgrade live.sqlite --by Maya --approve CODE
```

Use the same `--by` in both commands. The code covers this one file, the new program, the options and everything in the report. If anyone decides or tries something after the preview, the code stops working and you preview again. Then start the host with `frag --app live.sqlite serve`. Try the whole tour in [`examples/refunds`](../examples/refunds/README.md).

## In one step

After a repair you mostly want the session on the new program, and the report only if something in it matters. `--if-safe` does that.

```sh
frag --app new.shr upgrade live.sqlite --if-safe
frag --app new.shr serve --members members.json --db live.sqlite --upgrade
```

The first one moves the session at once and prints the report. The second does the same before the host starts. Both do nothing if the session runs this program already, so a script can always have them in it.

They stop and change nothing if a person has to look first: a past decision would come out differently or lead to other rows, waiting drafts or data would be left behind, an `always` would break, or somebody else would decide. Then the command says why and exits with status 1, and the report has the code for `--approve`. What failed before and works now stops nothing. Neither does code that nobody tried yet, or another number on the page, but read those in the report. `frag revert live.sqlite` goes back.

## Read the report

A terminal gets text. A pipe or `--json` gets the full report.

| Key | What it tells you |
| --- | --- |
| `differences` | Decisions the new program would block, allow or finish differently, or that would now wait for a second person. So is a [call](calls.md) that would give something else back. Each one starts from the checkpoint where somebody made it. |
| `restored` | Decisions that go back to their recorded outcome. You see these when you return to an earlier version. |
| `if_it_had_always_run` | Where each room would be if the same people had made the same decisions on the new program from the start. They might have decided differently. A decision that nobody approved stays undone. What the current version already gives is left out. Its `decisions` include the ones that only change because of an earlier one, which `differences` can't show. |
| `numbers_today` | Numbers on the page that change or disappear as soon as the session moves. Look here after a `--fill` or `--drop`. |
| `untested` | Changed code that this history never reached, or only saw go one way. [Look for a case](hunt.md). |
| `new_writes` | New columns and tables that past decisions would write to. The past has nothing to compare them with, so they are listed and don't hold a rollout. |
| `removed_rules` | Guards that are gone, and how many attempts each one refused here while this version ran. |
| `authority` | Changes to who may act, who reviews and who answers. A replay can miss these. |

If an app uses the date, each decision is replayed at its own moment. The numbers on the page are the ones of today at noon, on both versions. So a preview in the morning still holds in the afternoon, and you need a new one the next day.

If an app uses [`me()`](syntax.md#who-does-it), each decision is replayed as whoever made it. The numbers are those on the page of the last reviewer who did something in a room, and `seen_by` says who that is. Somebody else can see other ones, so let [a drill](syntax.md#drills) go there.

A refused attempt changed nothing, so it isn't in the decision history. The session file keeps it beside the history and replays it too. That is how a looser rule can show who would now get through. The file keeps up to 10,000 of them. Nothing detects one that somebody deleted. After the upgrade, the person who made an attempt can be [offered it again](desktop.md#ship-it), if it works now and the button still says the same.

## What happens to the session

- **Current rows stay as they are.** Mina still got $80 back. An upgrade fixes the code. It doesn't reverse a refund or any other effect.
- **History stays readable.** Every room gets an `upgraded` step. Earlier checkpoints still open with the screen people saw then. Verify replay checks each decision against the program that made it.
- **Waiting drafts are withdrawn.** Nobody has reviewed them against the new code. Ask for a fresh draft.
- **You can fork from before the upgrade.** The fork takes the rows from that checkpoint and runs the new program on them. Use it to make the same choice again on the fix.
- **A host still running the old program can't write.** It answers `409 session_upgraded` and says so in its log. Restart it.

## Go back

The session holds every program it has run.

```sh
frag versions live.sqlite
frag versions live.sqlite --source 1
frag revert live.sqlite
```

`revert` returns to the version before this one. Use `--to 1` for an earlier one. It works like an upgrade, with the same preview and code. Rows and decisions made since then stay. If the tables changed in between, it needs its own `--fill` and `--drop`.

## Change the tables

A new column needs a value for rows that already exist. Give a value such as `0`, `true`, `'"text"'`, `2026-01-31`, `09:30` or `none`, or copy another column with `@`. A column with a default, such as `left: Int = 0`, starts with that if you say nothing, and one that can be none, such as `due: Date?`, starts with none. If a column could be none and no longer can, the fill only goes to the rows where it was none. Leave a table or column behind with `--drop`.

```sh
frag --app new.shr upgrade live.sqlite \
  --fill orders.refunded=0 --fill orders.printed_name=@name --drop memos
```

If something is missing, the error lists every `--fill` and `--drop` you need. Read them before you copy them. A renamed column looks like one that went away and one that is new, so it asks then, also for a new column with a default. Only `@old_name` keeps its values. Renaming one value of an enum can't keep the others, because `--fill` gives every row the same value. Leave the old value in the enum until nothing uses it. A new table starts with the rows in the new program's seed file. Seed rows for existing tables are ignored, because the session already has its own. Earlier checkpoints still show what you dropped. If the session belongs to a packaged app, `--after` with [its last release](desktop.md#when-the-tables-change) adds what the releases before it needed.

An action can get other fields too. A new field that can stay empty counts as empty for every old decision, and one that the button sets itself gets that value. With any other change, nobody knows what people would have entered. The report lists those decisions as `takes other fields now: due (new), note (gone)`, and doesn't compare them or what came from them.

The upgrade is refused if a value doesn't fit its new type or if the new screen can't open the current rows of any room. A new capability appears under `new_capabilities`. If the session was started with a limited `--allow` list, pass `--allow` to set the new list.

## Move many sessions

```sh
frag --app new.shr rollout sessions/
```

Each session is replayed on its own history. One with nothing to look at is `ready`. One with a changed decision, a changed number, untried code, waiting drafts or a new capability is `held`, with the reason. So is one where each decision comes out the same alone, but not one after another. One that can't move, for example because a drill fails, is `failed`, and the others continue. The command exits with status 1 while anything is held or failed.

```text
Held (1)
  fabrikam
    step 3 Sam's refund(dollars: 40, order: 1)
      would be refused: That is more than Mina paid.

Held only because nobody there tried the new code (1)
  contoso
    spark refund: require o.refunded + dollars <= o.paid else … · never refused anyone
```

Read the full report with `upgrade`, then name the session with `--accept fabrikam`. Separate several names with commas. `--accept-untried` accepts every session held only because it never tried the new code. Add the printed code with `--approve`. It covers the files that would move and the report each one moves on, so a decision in any of them voids it. Run the command again later and sessions already on the release are `current`.

A session that runs [a customer's own version](customers.md) keeps it. A folder means the `.sqlite` files directly inside it.

## Limits

- Only SQLite sessions can be upgraded. Workers, Postgres and [workflow runs](workflows.md) can't. They don't keep refused attempts either.
- After an upgrade, `compare`, recording downloads and Worker bundles refuse the session, because they read one version of an app. Copy the `.sqlite` file to move it.
- The report covers decisions people and agents actually made. An empty list doesn't prove the new program is right. Keep writing [drills](sessions.md#test-a-conversation).
- `--by` is a label typed by whoever has the file. It isn't a sign-in.
